//! Integrated terminal: the user's shell or a running program.

use std::{
    collections::HashMap,
    ffi::OsString,
    ops::Range,
    os::unix::ffi::OsStringExt as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, Term, TermMode, cell::Flags},
    tty::{self, Options, Shell},
    vte::ansi::{Color, NamedColor},
};
use gpui_kit::{
    App, AppContext as _, Bounds, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable,
    FontStyle, FontWeight, HighlightStyle, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _,
    Pixels, Render, Rgba, ScrollEvent, SharedString, Styled as _, StyledText, Task, Window, canvas,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex, v_flex,
    },
    div, font,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

/// Line height relative to the font.
const LINE_HEIGHT: f32 = 19. / 13.;

/// What to run in the terminal.
#[derive(Debug, Clone, Default)]
pub struct TerminalCommand {
    pub title: SharedString,
    pub folder: PathBuf,
    /// Program and arguments. `None` opens the user's shell.
    pub program: Option<(String, Vec<String>)>,
    pub environment: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    Exited,
    CloseRequested,
}

#[derive(Clone)]
struct Proxy(async_channel::Sender<Event>);

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        self.0.try_send(event).ok();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GridSize {
    columns: usize,
    lines: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// Text of a line and its styled spans.
type StyledLine = (String, Vec<(Range<usize>, HighlightStyle)>);

pub struct TerminalPanel {
    command: TerminalCommand,
    terminal: Arc<FairMutex<Term<Proxy>>>,
    /// `None` if the program could not be started.
    sender: Option<EventLoopSender>,
    device: Option<PathBuf>,
    exit: Option<SharedString>,
    size: GridSize,
    cell_width: Pixels,
    line_height: Pixels,
    bounds: Bounds<Pixels>,
    focus_handle: FocusHandle,
    _task: Task<()>,
}

impl EventEmitter<TerminalEvent> for TerminalPanel {}
impl EventEmitter<PanelEvent> for TerminalPanel {}

impl TerminalPanel {
    pub fn new(command: TerminalCommand, cx: &mut Context<Self>) -> Self {
        let (events, received) = async_channel::unbounded();
        let size = GridSize { columns: 100, lines: 10 };
        let proxy = Proxy(events);
        let terminal = Term::new(Config::default(), &size, proxy.clone());
        let terminal = Arc::new(FairMutex::new(terminal));
        let (sender, device, exit) = match start(&command, size, terminal.clone(), proxy) {
            Ok((sender, device)) => (Some(sender), Some(device), None),
            Err(error) => (None, None, Some(format!("Não foi possível iniciar: {error}").into())),
        };
        let task = cx.spawn(async move |this, cx| {
            while let Ok(event) = received.recv().await {
                let mut events = vec![event];
                // A chatty program produces thousands of notifications per second; one frame is enough.
                cx.background_executor().timer(Duration::from_millis(8)).await;
                while let Ok(event) = received.try_recv() {
                    events.push(event);
                }
                let updated = this.update(cx, |this, cx| {
                    for event in events {
                        this.on_event(event, cx);
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
        });
        Self {
            command,
            terminal,
            sender,
            device,
            exit,
            size,
            cell_width: px(8.),
            line_height: px(19.),
            bounds: Bounds::default(),
            focus_handle: cx.focus_handle(),
            _task: task,
        }
    }

    pub fn is_running(&self) -> bool {
        self.exit.is_none()
    }

    /// Ends the program as if the terminal window had been closed.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.finish("Interrompido".into(), cx);
    }

    /// Ends the terminal with a message at the bottom.
    pub fn finish(&mut self, message: SharedString, cx: &mut Context<Self>) {
        if let Some(sender) = self.sender.take() {
            // What the program wrote last may still be on its way to the screen.
            let timer = cx.background_executor().timer(Duration::from_millis(200));
            cx.background_spawn(async move {
                timer.await;
                sender.send(Msg::Shutdown).ok();
            })
            .detach();
        }
        if self.exit.is_none() {
            self.exit = Some(message);
            cx.emit(TerminalEvent::Exited);
        }
        cx.notify();
    }

    /// System terminal, such as `/dev/pts/3`, for another process to use. `None` if it did not open.
    pub fn device(&self) -> Option<&Path> {
        self.device.as_deref()
    }

    /// Everything on screen and in the scrollback.
    pub fn contents(&self) -> String {
        let terminal = self.terminal.lock();
        let start = Point::new(terminal.topmost_line(), Column(0));
        let end = Point::new(terminal.bottommost_line(), terminal.last_column());
        terminal.bounds_to_string(start, end)
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::PtyWrite(text) => self.write(text.into_bytes()),
            Event::TextAreaSizeRequest(format) => {
                let text = format(window_size(self.size, self.cell_width, self.line_height));
                self.write(text.into_bytes());
            }
            Event::ClipboardStore(_, text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text))
            }
            Event::ChildExit(status) if self.exit.is_none() => {
                self.exit = Some(match status.code() {
                    Some(code) => format!("Encerrado com código {code}").into(),
                    None => "Encerrado por um sinal".into(),
                });
                cx.emit(TerminalEvent::Exited);
            }
            _ => {}
        }
    }

    fn write(&self, bytes: Vec<u8>) {
        if let Some(sender) = &self.sender {
            sender.send(Msg::Input(bytes.into())).ok();
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        let bracketed = self.terminal.lock().mode().contains(TermMode::BRACKETED_PASTE);
        // The end of the pasted text cannot come from inside it, or the rest would be executed.
        let text = text.replace('\x1b', "").replace("\r\n", "\r").replace('\n', "\r");
        self.write(match bracketed {
            true => format!("\x1b[200~{text}\x1b[201~").into_bytes(),
            false => text.into_bytes(),
        });
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.terminal.lock().selection_to_string()
            && !text.is_empty()
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.control && modifiers.shift {
            match keystroke.key.as_str() {
                "c" => self.copy(cx),
                "v" => self.paste(cx),
                _ => return,
            }
            return cx.stop_propagation();
        }
        let app_cursor = self.terminal.lock().mode().contains(TermMode::APP_CURSOR);
        if let Some(bytes) = key_bytes(keystroke, app_cursor) {
            {
                let mut terminal = self.terminal.lock();
                terminal.selection = None;
                terminal.scroll_display(Scroll::Bottom);
            }
            self.write(bytes);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(self.line_height).y / self.line_height;
        let lines = if delta > 0. { delta.ceil() } else { delta.floor() } as i32;
        let mode = *self.terminal.lock().mode();
        if mode.contains(TermMode::ALT_SCREEN) {
            // Full-screen programs, such as less, do not use the scrollback: they scroll with the arrow keys.
            let arrow = if lines > 0 { "up" } else { "down" };
            let keystroke = Keystroke { key: arrow.into(), ..Keystroke::default() };
            if let Some(bytes) = key_bytes(&keystroke, mode.contains(TermMode::APP_CURSOR)) {
                self.write(bytes.repeat(lines.unsigned_abs() as usize));
            }
            return;
        }
        self.terminal.lock().scroll_display(Scroll::Delta(lines));
        cx.notify();
    }

    /// Cell under the pointer and which side of it.
    fn point_at(&self, position: gpui_kit::Point<Pixels>) -> (Point, Side) {
        let x = ((position.x - self.bounds.origin.x) / self.cell_width).max(0.);
        let y = ((position.y - self.bounds.origin.y) / self.line_height).max(0.);
        let column = (x as usize).min(self.size.columns.saturating_sub(1));
        let line = (y as usize).min(self.size.lines.saturating_sub(1));
        let offset = self.terminal.lock().grid().display_offset();
        let side = if x.fract() < 0.5 { Side::Left } else { Side::Right };
        (Point::new(Line(line as i32 - offset as i32), Column(column)), side)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        let (point, side) = self.point_at(event.position);
        if event.modifiers.control {
            let text: String = {
                let terminal = self.terminal.lock();
                let row = &terminal.grid()[point.line];
                (0..self.size.columns).map(|column| row[Column(column)].c).collect()
            };
            if let Some(url) = url_at(&text, point.column.0) {
                cx.open_url(url);
            }
            return;
        }
        let kind = match event.click_count {
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        self.terminal.lock().selection = Some(Selection::new(kind, point, side));
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (point, side) = self.point_at(event.position);
        if let Some(selection) = &mut self.terminal.lock().selection {
            selection.update(point, side);
            cx.notify();
        }
    }

    fn fit(
        &mut self,
        bounds: Bounds<Pixels>,
        (cell_width, line_height): (Pixels, Pixels),
        cx: &mut Context<Self>,
    ) {
        self.bounds = bounds;
        let size = GridSize {
            columns: ((bounds.size.width / cell_width) as usize).max(2),
            lines: ((bounds.size.height / line_height) as usize).max(1),
        };
        if (size, cell_width, line_height) == (self.size, self.cell_width, self.line_height) {
            return;
        }
        (self.size, self.cell_width, self.line_height) = (size, cell_width, line_height);
        self.terminal.lock().resize(size);
        if let Some(sender) = &self.sender {
            sender.send(Msg::Resize(window_size(size, cell_width, line_height))).ok();
        }
        cx.notify();
    }

    /// Each visible line with its text and colored spans.
    fn lines(&self, focused: bool, cx: &App) -> Vec<StyledLine> {
        let terminal = self.terminal.lock();
        let content = terminal.renderable_content();
        let offset = content.display_offset as i32;
        let cursor = (content.mode.contains(TermMode::SHOW_CURSOR) && self.exit.is_none())
            .then_some(content.cursor.point);
        let mut lines = vec![StyledLine::default(); self.size.lines];
        for cell in content.display_iter {
            let Some((text, styles)) = usize::try_from(cell.point.line.0 + offset)
                .ok()
                .and_then(|line| lines.get_mut(line))
            else {
                continue;
            };
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let mut foreground = resolve(cell.fg, cx);
            let mut background = match cell.bg {
                Color::Named(NamedColor::Background) => None,
                color => Some(resolve(color, cx)),
            };
            if cell.flags.contains(Flags::INVERSE) {
                let swapped = background.unwrap_or_else(|| editor_background(cx));
                (foreground, background) = (swapped, Some(foreground));
            }
            if content.selection.is_some_and(|selection| selection.contains(cell.point)) {
                background = Some(cx.theme().selection);
            }
            if cursor == Some(cell.point) {
                let color = cx.theme().primary;
                background = Some(if focused { color } else { color.opacity(0.4) });
                foreground = if focused { cx.theme().primary_foreground } else { foreground };
            }
            let style = HighlightStyle {
                color: Some(if cell.flags.contains(Flags::DIM) {
                    foreground.opacity(0.7)
                } else {
                    foreground
                }),
                background_color: background,
                font_weight: cell.flags.contains(Flags::BOLD).then_some(FontWeight::BOLD),
                font_style: cell.flags.contains(Flags::ITALIC).then_some(FontStyle::Italic),
                ..Default::default()
            };
            let start = text.len();
            let hidden =
                cell.flags.contains(Flags::HIDDEN) || cell.c == '\t' || cell.c.is_control();
            text.push(if hidden { ' ' } else { cell.c });
            text.extend(cell.zerowidth().into_iter().flatten());
            match styles.last_mut() {
                Some((range, last)) if *last == style => range.end = text.len(),
                _ => styles.push((start..text.len(), style)),
            }
        }
        lines
    }
}

impl Drop for TerminalPanel {
    fn drop(&mut self) {
        if let Some(sender) = &self.sender {
            sender.send(Msg::Shutdown).ok();
        }
    }
}

fn start(
    command: &TerminalCommand,
    size: GridSize,
    terminal: Arc<FairMutex<Term<Proxy>>>,
    proxy: Proxy,
) -> std::io::Result<(EventLoopSender, PathBuf)> {
    let mut environment = command.environment.clone();
    environment.insert("TERM".into(), "xterm-256color".into());
    environment.insert("COLORTERM".into(), "truecolor".into());
    let options = Options {
        shell: command.program.clone().map(|(program, arguments)| Shell::new(program, arguments)),
        working_directory: Some(command.folder.clone()),
        drain_on_exit: true,
        env: environment,
    };
    let pty = tty::new(&options, window_size(size, px(8.), px(19.)), 0)?;
    let device = rustix::pty::ptsname(pty.file(), Vec::new())?;
    let device = PathBuf::from(OsString::from_vec(device.into_bytes()));
    let event_loop = EventLoop::new(terminal, proxy, pty, true, false)?;
    let sender = event_loop.channel();
    event_loop.spawn();
    Ok((sender, device))
}

fn window_size(size: GridSize, cell_width: Pixels, line_height: Pixels) -> WindowSize {
    WindowSize {
        num_lines: size.lines as u16,
        num_cols: size.columns as u16,
        cell_width: f32::from(cell_width) as u16,
        cell_height: f32::from(line_height) as u16,
    }
}

/// Terminal color in the theme palette.
fn resolve(color: Color, cx: &App) -> Hsla {
    let theme = cx.theme();
    let basic = |index: u8| match index % 8 {
        0 if index < 8 => theme.muted_foreground,
        0 => theme.muted_foreground,
        1 => theme.danger,
        2 => theme.success,
        3 => theme.warning,
        4 => theme.info,
        5 => theme.primary,
        6 => theme.cyan,
        _ => theme.foreground,
    };
    let rgb = |r: u8, g: u8, b: u8| {
        let part = |value: u8| f32::from(value) / 255.;
        Hsla::from(Rgba { r: part(r), g: part(g), b: part(b), a: 1. })
    };
    match color {
        Color::Spec(color) => rgb(color.r, color.g, color.b),
        Color::Indexed(index @ 0..=15) => basic(index),
        Color::Indexed(index @ 16..=231) => {
            // 6x6x6 color cube of the xterm standard.
            let level = |step: u8| if step == 0 { 0 } else { 55 + step * 40 };
            let index = index - 16;
            rgb(level(index / 36), level(index / 6 % 6), level(index % 6))
        }
        Color::Indexed(index) => {
            let gray = 8 + (index - 232) * 10;
            rgb(gray, gray, gray)
        }
        Color::Named(NamedColor::Background) => editor_background(cx),
        Color::Named(name) if (name as usize) < 16 => basic(name as u8),
        Color::Named(NamedColor::DimForeground) => theme.muted_foreground,
        Color::Named(name)
            if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize)
                .contains(&(name as usize)) =>
        {
            basic((name as usize - NamedColor::DimBlack as usize) as u8).opacity(0.7)
        }
        Color::Named(_) => theme.foreground,
    }
}

/// Web address written at the column, counted in characters.
fn url_at(line: &str, column: usize) -> Option<&str> {
    let (offset, _) = line.char_indices().nth(column)?;
    let start = line[..offset].rfind(char::is_whitespace).map_or(0, |start| start + 1);
    let end = line[offset..].find(char::is_whitespace).map_or(line.len(), |end| offset + end);
    let word = line.get(start..end)?;
    let url = &word[word.find("http://").or_else(|| word.find("https://"))?..];
    Some(url.trim_end_matches(['.', ',', ';', ')', ']', '>', '"', '\'']))
}

/// Bytes a terminal expects for a key. `None` leaves the key to the window.
fn key_bytes(keystroke: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let modifiers = keystroke.modifiers;
    if modifiers.platform {
        return None;
    }
    // xterm code for Shift, Alt and Ctrl combined with special keys.
    let code = 1
        + u8::from(modifiers.shift)
        + 2 * u8::from(modifiers.alt)
        + 4 * u8::from(modifiers.control);
    let arrow = |letter: char| match (code, app_cursor) {
        (1, true) => format!("\x1bO{letter}"),
        (1, false) => format!("\x1b[{letter}"),
        _ => format!("\x1b[1;{code}{letter}"),
    };
    let tilde = |number: u8| match code {
        1 => format!("\x1b[{number}~"),
        _ => format!("\x1b[{number};{code}~"),
    };
    let text = match keystroke.key.as_str() {
        "enter" => "\r".into(),
        "tab" if modifiers.shift => "\x1b[Z".into(),
        "tab" => "\t".into(),
        "escape" => "\x1b".into(),
        "backspace" if modifiers.control => "\x08".into(),
        "backspace" if modifiers.alt => "\x1b\x7f".into(),
        "backspace" => "\x7f".into(),
        "up" => arrow('A'),
        "down" => arrow('B'),
        "right" => arrow('C'),
        "left" => arrow('D'),
        "home" => arrow('H'),
        "end" => arrow('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "space" if modifiers.control => "\0".into(),
        key if modifiers.control => {
            let mut chars = key.chars();
            let (Some(letter), None) = (chars.next(), chars.next()) else { return None };
            let byte = match letter.to_ascii_lowercase() {
                letter @ 'a'..='z' => letter as u8 - b'a' + 1,
                '[' => 0x1b,
                '\\' => 0x1c,
                ']' => 0x1d,
                _ => return None,
            };
            return Some(if modifiers.alt { vec![0x1b, byte] } else { vec![byte] });
        }
        _ => {
            let text = keystroke.key_char.clone()?;
            if modifiers.alt { format!("\x1b{text}") } else { text }
        }
    };
    Some(text.into_bytes())
}

impl BasePanel for TerminalPanel {
    fn panel_name(&self) -> &'static str {
        "terminal"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for TerminalPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.command.title.clone();
        h_flex()
            .gap_1p5()
            .when(self.is_running() && self.command.program.is_some(), |tab| {
                tab.child(Icon::new(AppIcon::Play).size(ui(12.)).text_color(cx.theme().success))
            })
            .child(title.clone())
            .child(
                div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                    Button::new("close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                        .tooltip("Encerrar e fechar")
                        .accessibility_label(format!("Fechar terminal {title}"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TerminalEvent::CloseRequested);
                        })),
                ),
            )
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for TerminalPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TerminalPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let family = cx.theme().mono_font_family.clone();
        let font_size = cx.theme().mono_font_size;
        let line_height = font_size * LINE_HEIGHT;
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&font(family.clone()));
        let cell_width = text_system.ch_advance(font_id, font_size).unwrap_or(px(8.));
        let focused = self.focus_handle.is_focused(window);
        let this = cx.entity();
        let rows = self.lines(focused, cx).into_iter().map(|(text, styles)| {
            div()
                .h(line_height)
                .whitespace_nowrap()
                .child(StyledText::new(text).with_highlights(styles))
        });
        v_flex()
            .id("terminal")
            .size_full()
            .p(ui(8.))
            .bg(editor_background(cx))
            .key_context("Terminal")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .font_family(family)
                    .text_size(font_size)
                    .line_height(line_height)
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                    .on_mouse_move(cx.listener(Self::on_mouse_move))
                    .on_scroll(cx.listener(Self::on_scroll))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                window.on_next_frame(move |_, cx| {
                                    this.update(cx, |this, cx| {
                                        this.fit(bounds, (cell_width, line_height), cx)
                                    });
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .children(rows),
            )
            .children(self.exit.clone().map(|exit| {
                div()
                    .flex_none()
                    .pt_1()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(exit)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(keys: &'static str, text: Option<&str>) -> Option<String> {
        let mut keystroke = Keystroke::parse(keys).unwrap();
        keystroke.key_char = text.map(Into::into);
        key_bytes(&keystroke, false).map(|bytes| String::from_utf8(bytes).unwrap())
    }

    #[test]
    fn typed_text_keeps_accents() {
        assert_eq!(bytes("a", Some("ã")).as_deref(), Some("ã"));
        assert_eq!(bytes("alt-b", Some("b")).as_deref(), Some("\x1bb"));
        assert_eq!(bytes("f5", None), None);
    }

    #[test]
    fn control_keys_become_control_codes() {
        assert_eq!(bytes("ctrl-c", None).as_deref(), Some("\x03"));
        assert_eq!(bytes("ctrl-d", None).as_deref(), Some("\x04"));
        assert_eq!(bytes("enter", None).as_deref(), Some("\r"));
        assert_eq!(bytes("backspace", None).as_deref(), Some("\x7f"));
        assert_eq!(bytes("ctrl-left", None).as_deref(), Some("\x1b[1;5D"));
        assert_eq!(bytes("shift-tab", None).as_deref(), Some("\x1b[Z"));
    }

    #[test]
    fn finds_the_address_under_the_pointer() {
        let line = "olá: ouvindo em (http://localhost:5210). Pronto";
        assert_eq!(url_at(line, 25), Some("http://localhost:5210"));
        assert_eq!(url_at(line, 2), None);
        assert_eq!(url_at(line, 45), None);
        assert_eq!(url_at("", 0), None);
    }

    #[test]
    fn arrows_follow_the_application_mode() {
        let up = Keystroke::parse("up").unwrap();
        assert_eq!(key_bytes(&up, true).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(&up, false).unwrap(), b"\x1b[A");
    }
}

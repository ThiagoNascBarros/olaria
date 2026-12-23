//! "Ir para Tudo" (Go to all), as in Visual Studio: files, recent files, types, members and
//! lines in one list, with prefixes (`f:`, `r:`, `t:`, `m:`, `#`, `:`) and filter buttons.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledText, Subscription,
    TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::{
    navigation::{Filter, Query, Symbol, SymbolKind, symbols::search_name},
    support::fuzzy,
};

use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

const VISIBLE: usize = 12;
/// Most results kept, as Visual Studio does not show thousands either.
const LIMIT: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoToAllEvent {
    /// The text or the scope changed: the symbols must be asked again.
    Query(Query, Scope),
    /// The selection moved with the arrows: show the file without leaving the box.
    Preview(PathBuf, Option<(u32, u32)>),
    /// Open the file, or stay in the current one when only the line was typed. Line and column
    /// start at 0.
    Go(Option<PathBuf>, Option<(u32, u32)>),
    /// "Procurar…" while choosing the file to compare with: the system's file picker.
    Browse,
    Dismiss,
}

/// Where the symbols come from, as the box's ⚙ menu in Visual Studio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Solution,
    CurrentDocument,
}

/// Whether the C# server can answer the symbols.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SymbolStatus {
    /// No C# server for this solution, or it failed: only files.
    #[default]
    Unavailable,
    /// The server is loading the solution or the answer has not come.
    Loading,
    Ready,
}

#[derive(Clone)]
pub struct FileEntry {
    pub path: PathBuf,
    /// Path relative to the solution.
    pub label: SharedString,
}

/// The icon of a type or a member, also in the "Hierarquia" window.
pub fn symbol_icon(kind: SymbolKind) -> AppIcon {
    match kind {
        SymbolKind::Class | SymbolKind::Other => AppIcon::Box,
        SymbolKind::Interface => AppIcon::PlugConnected,
        SymbolKind::Struct => AppIcon::Branches,
        SymbolKind::Enum => AppIcon::TextBulletList,
        SymbolKind::Delegate => AppIcon::Link,
        SymbolKind::Method | SymbolKind::Constructor => AppIcon::Cube,
        SymbolKind::Property => AppIcon::Wrench,
        SymbolKind::Field => AppIcon::Tag,
        SymbolKind::Event => AppIcon::Flash,
        SymbolKind::EnumMember | SymbolKind::Constant => AppIcon::NumberSymbol,
        SymbolKind::Namespace => AppIcon::Braces,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    File,
    Recent,
    Symbol(SymbolKind),
    Line,
}

impl RowKind {
    /// Ties go to types, then members, then files, as in Visual Studio.
    fn rank(self) -> u8 {
        match self {
            Self::Line => 0,
            Self::Symbol(kind) if kind.is_type() => 1,
            Self::Symbol(_) => 2,
            Self::Recent => 3,
            Self::File => 4,
        }
    }

    fn icon(self) -> AppIcon {
        match self {
            Self::File => AppIcon::DocumentText,
            Self::Recent => AppIcon::History,
            Self::Line => AppIcon::NumberRow,
            Self::Symbol(kind) => symbol_icon(kind),
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::File => "arquivo",
            Self::Recent => "recente",
            Self::Line => "linha",
            Self::Symbol(kind) => kind.label(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub label: SharedString,
    /// Container and file, on the right.
    pub detail: SharedString,
    pub path: Option<PathBuf>,
    pub position: Option<(u32, u32)>,
    /// Byte ranges of `label` that matched what was typed, in bold.
    pub bold: Vec<Range<usize>>,
    score: i32,
}

impl Row {
    fn key(&self) -> (SharedString, Option<PathBuf>, Option<(u32, u32)>) {
        (self.label.clone(), self.path.clone(), self.position)
    }
}

/// What the list shows for `query`. `root` makes symbol paths relative.
pub fn rows(
    query: &Query,
    files: &[FileEntry],
    recent: &[FileEntry],
    symbols: &[Symbol],
    root: &Path,
) -> Vec<Row> {
    let line = query.line.map(|line| (line - 1, query.column.unwrap_or(1) - 1));
    if query.filter == Some(Filter::Line) {
        let label = match query.line {
            Some(line) => format!("Ir para a linha {line}"),
            None => "Digite o número da linha".to_owned(),
        };
        let row = Row {
            kind: RowKind::Line,
            label: label.into(),
            detail: "documento atual".into(),
            path: None,
            position: line,
            bold: Vec::new(),
            score: 0,
        };
        return vec![row];
    }
    let text = query.text.as_str();
    let mut found = Vec::new();
    let mut file_row = |kind: RowKind, file: &FileEntry, score: i32, bold: Vec<Range<usize>>| {
        let (folder, name) = file.label.rsplit_once('/').unwrap_or(("", &file.label));
        let offset = file.label.len() - name.len();
        let bold = bold
            .into_iter()
            .filter(|range| range.start >= offset)
            .map(|range| range.start - offset..range.end - offset)
            .collect();
        found.push(Row {
            kind,
            label: name.to_owned().into(),
            detail: folder.to_owned().into(),
            path: Some(file.path.clone()),
            position: line,
            bold,
            score,
        });
    };
    if query.shows(Filter::Recent) {
        for (index, file) in recent.iter().enumerate() {
            let recency = -(index as i32);
            match text.is_empty() {
                // With nothing typed, the recent files are what "Tudo" shows first.
                true => file_row(RowKind::Recent, file, 1000 + recency, Vec::new()),
                false => {
                    if let Some((score, bold)) = matched(text, &file.label) {
                        file_row(RowKind::Recent, file, score + 5 + recency / 10, bold);
                    }
                }
            }
        }
    }
    if query.shows(Filter::Files) {
        let shown: Vec<&PathBuf> = match query.filter {
            Some(Filter::Files) => Vec::new(),
            _ => recent.iter().map(|file| &file.path).collect(),
        };
        for file in files.iter().filter(|file| !shown.contains(&&file.path)) {
            match text.is_empty() {
                true => file_row(RowKind::File, file, 0, Vec::new()),
                false => {
                    if let Some((score, bold)) = matched(text, &file.label) {
                        file_row(RowKind::File, file, score, bold);
                    }
                }
            }
        }
    }
    for symbol in symbols.iter().filter(|symbol| symbol.kind.fits(query.filter)) {
        let name = search_name(&symbol.name);
        let (score, bold) = match text.is_empty() {
            true => (0, Vec::new()),
            false => match matched(text, name) {
                Some(found) => found,
                None => continue,
            },
        };
        let file = symbol.path.strip_prefix(root).unwrap_or(&symbol.path);
        let file = file.file_name().unwrap_or(file.as_os_str()).to_string_lossy();
        let detail = match symbol.container.as_str() {
            "" => file.into_owned(),
            container => format!("{container} · {file}"),
        };
        found.push(Row {
            kind: RowKind::Symbol(symbol.kind),
            label: symbol.name.clone().into(),
            detail: detail.into(),
            path: Some(symbol.path.clone()),
            position: Some((symbol.line, symbol.column)),
            bold,
            score,
        });
    }
    // Stable: with equal scores, the order the provider gave (files sorted by path) stays.
    found.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.kind.rank().cmp(&b.kind.rank())));
    found.truncate(LIMIT);
    found
}

/// Fuzzy match with the matched letters as byte ranges.
fn matched(query: &str, text: &str) -> Option<(i32, Vec<Range<usize>>)> {
    let (score, positions) = fuzzy::matched(query, text)?;
    let starts: Vec<(usize, char)> = text.char_indices().collect();
    let bold = positions
        .into_iter()
        .filter_map(|at| starts.get(at).map(|&(start, letter)| start..start + letter.len_utf8()))
        .collect();
    Some((score, bold))
}

pub struct GoToAll {
    files: Rc<Vec<FileEntry>>,
    recent: Vec<FileEntry>,
    symbols: Vec<Symbol>,
    symbol_status: SymbolStatus,
    scope: Scope,
    root: PathBuf,
    shown: Vec<Row>,
    selected: usize,
    query: Entity<InputState>,
    /// The title while choosing the second file of a comparison, as "Comparar Pedido.cs com…".
    comparing: Option<SharedString>,
    _subscription: Subscription,
}

impl EventEmitter<GoToAllEvent> for GoToAll {}

impl GoToAll {
    /// Opens with `filter` chosen, as `Ctrl+P` (files) or `Ctrl+1, T` (types) do.
    pub fn new(
        filter: Option<Filter>,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Pesquisar arquivos, tipos e membros (f: r: t: m: # :)")
        });
        query.update(cx, |query, cx| {
            if filter.is_some() {
                query.set_value(Query::with_filter("", filter), window, cx);
            }
            query.focus(window, cx);
        });
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.selected = 0;
                this.changed(cx);
            }
            InputEvent::PressEnter { .. } => this.confirm(this.selected, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        Self {
            files: Rc::default(),
            recent: Vec::new(),
            symbols: Vec::new(),
            symbol_status: SymbolStatus::default(),
            scope: Scope::default(),
            root,
            shown: Vec::new(),
            selected: 0,
            query,
            comparing: None,
            _subscription: subscription,
        }
    }

    /// Chooses the file to compare with: only files, no previews, and "Procurar…" for a file
    /// outside the solution.
    pub fn comparing(&mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.comparing = Some(title.into());
        cx.notify();
    }

    pub fn is_comparing(&self) -> bool {
        self.comparing.is_some()
    }

    pub fn set_files(&mut self, files: Vec<FileEntry>, cx: &mut Context<Self>) {
        self.files = Rc::new(files);
        self.refilter(cx);
    }

    pub fn set_recent(&mut self, recent: Vec<FileEntry>, cx: &mut Context<Self>) {
        self.recent = recent;
        self.refilter(cx);
    }

    /// Symbols for `text`, which may be older than what is in the box now.
    pub fn set_symbols(
        &mut self,
        text: &str,
        symbols: Vec<Symbol>,
        status: SymbolStatus,
        cx: &mut Context<Self>,
    ) {
        if self.parsed(cx).text != text && status == SymbolStatus::Ready {
            return;
        }
        self.symbols = symbols;
        self.symbol_status = status;
        self.refilter(cx);
    }

    /// Brings the focus back to the box, after a preview opened a tab.
    pub fn focus_query(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |query, cx| query.focus(window, cx));
    }

    pub fn query(&self, cx: &gpui_kit::App) -> Query {
        self.parsed(cx)
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    pub fn rows(&self) -> &[Row] {
        &self.shown
    }

    fn parsed(&self, cx: &gpui_kit::App) -> Query {
        Query::parse(&self.query.read(cx).value())
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let query = self.parsed(cx);
        // The symbols are those of the previous text until the new ones arrive; they are
        // filtered by the new text, so the list does not blink.
        cx.emit(GoToAllEvent::Query(query, self.scope));
        self.refilter(cx);
    }

    /// Recomputes the list, keeping the chosen row selected when new results arrive.
    fn refilter(&mut self, cx: &mut Context<Self>) {
        let kept = self.shown.get(self.selected).map(Row::key);
        let query = self.parsed(cx);
        let files: &[FileEntry] = match self.scope {
            Scope::Solution => &self.files,
            Scope::CurrentDocument => &[],
        };
        let recent: &[FileEntry] = match self.scope {
            Scope::Solution => &self.recent,
            Scope::CurrentDocument => &[],
        };
        self.shown = rows(&query, files, recent, &self.symbols, &self.root);
        self.selected = kept
            .and_then(|kept| self.shown.iter().position(|row| row.key() == kept))
            .filter(|_| self.selected > 0)
            .unwrap_or(0);
        cx.notify();
    }

    fn set_filter(&mut self, filter: Option<Filter>, window: &mut Window, cx: &mut Context<Self>) {
        let text = Query::with_filter(&self.query.read(cx).value(), filter);
        self.query.update(cx, |query, cx| {
            query.set_value(text, window, cx);
            query.focus(window, cx);
        });
        self.selected = 0;
        self.changed(cx);
    }

    fn toggle_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scope = match self.scope {
            Scope::Solution => Scope::CurrentDocument,
            Scope::CurrentDocument => Scope::Solution,
        };
        self.symbols.clear();
        self.query.update(cx, |query, cx| query.focus(window, cx));
        self.changed(cx);
    }

    fn confirm(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.shown.get(index) else { return };
        if row.kind == RowKind::Line && row.position.is_none() {
            return;
        }
        cx.emit(GoToAllEvent::Go(row.path.clone(), row.position));
    }

    fn preview(&self, cx: &mut Context<Self>) {
        if self.comparing.is_some() {
            return;
        }
        if let Some(Row { path: Some(path), position, .. }) = self.shown.get(self.selected) {
            cx.emit(GoToAllEvent::Preview(path.clone(), *position));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.shown.len().saturating_sub(1);
        match event.keystroke.key.as_str() {
            "down" => self.selected = if self.selected >= last { 0 } else { self.selected + 1 },
            "up" => self.selected = self.selected.checked_sub(1).unwrap_or(last),
            "escape" => {
                cx.emit(GoToAllEvent::Dismiss);
                cx.stop_propagation();
                return;
            }
            _ => return,
        }
        cx.stop_propagation();
        self.preview(cx);
        cx.notify();
    }

    /// The title and "Procurar…", in place of the filters, while choosing a file to compare.
    fn render_comparing(&self, title: SharedString, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .px_3()
            .pb_2()
            .gap_2()
            .child(
                div()
                    .id("go-to-compare-title")
                    .aria_label(title.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_medium()
                    .child(title)
                    .test_support(),
            )
            .child(
                Button::new("go-to-browse")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(AppIcon::FolderOpen).small())
                    .label("Procurar...")
                    .tooltip("Escolher um arquivo fora da solução")
                    .accessibility_label("Procurar")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(GoToAllEvent::Browse))),
            )
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self.parsed(cx).filter;
        let mut buttons = vec![(None, "Tudo")];
        buttons.extend(Filter::ALL.map(|filter| (Some(filter), filter.label())));
        h_flex()
            .px_3()
            .pb_2()
            .gap_1()
            .flex_wrap()
            .children(buttons.into_iter().enumerate().map(|(index, (filter, label))| {
                Button::new(("go-to-filter", index))
                    .xsmall()
                    .label(label)
                    .accessibility_label(format!("Filtro {label}"))
                    .map(|button| match chosen == filter {
                        true => button.primary(),
                        false => button.ghost(),
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_filter(filter, window, cx);
                    }))
            }))
            .child(div().flex_1())
            .child(
                Button::new("go-to-scope")
                    .xsmall()
                    .icon(Icon::new(AppIcon::DocumentText).small())
                    .label("Documento atual")
                    .accessibility_label("Somente o documento atual")
                    .map(|button| match self.scope {
                        Scope::CurrentDocument => button.primary(),
                        Scope::Solution => button.ghost(),
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_scope(window, cx))),
            )
    }

    fn render_row(
        &self,
        index: usize,
        row: &Row,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let color = match row.kind {
            RowKind::Symbol(kind) if kind.is_type() => accents(cx).amber,
            RowKind::Symbol(_) => accents(cx).blue,
            RowKind::Line => accents(cx).clay,
            RowKind::File | RowKind::Recent => accents(cx).teal,
        };
        let bold = HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            color: Some(cx.theme().primary),
            ..Default::default()
        };
        let label = StyledText::new(row.label.clone())
            .with_highlights(row.bold.iter().map(|range| (range.clone(), bold)));
        let muted = cx.theme().muted_foreground;
        Button::new(("go-to-row", index))
            .ghost()
            .w_full()
            .h(ui(32.))
            .px_4()
            .rounded(px(0.))
            .accessibility_label(row.label.clone())
            .when(index == self.selected, |row| row.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, _, _, cx| this.confirm(index, cx)))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(Icon::new(row.kind.icon()).small().text_color(color))
                    .child(div().flex_none().font_medium().child(label))
                    .child(div().flex_none().text_xs().text_color(muted).child(row.kind.word()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .text_xs()
                            .text_color(muted)
                            .child(row.detail.clone()),
                    ),
            )
    }
}

impl Render for GoToAll {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = self.selected.saturating_sub(VISIBLE - 1);
        let shown: Vec<_> = self.shown.iter().enumerate().skip(first).take(VISIBLE).collect();
        let rows: Vec<_> =
            shown.into_iter().map(|(index, row)| self.render_row(index, row, cx)).collect();
        let query = self.parsed(cx);
        let status = match self.symbol_status {
            _ if query.filter.is_some_and(|filter| !filter.is_symbol()) => None,
            SymbolStatus::Loading => Some("Procurando símbolos do C#..."),
            SymbolStatus::Unavailable if query.filter.is_some_and(Filter::is_symbol) => {
                Some("O C# não está disponível: só arquivos são mostrados.")
            }
            _ => None,
        };
        let empty = self.shown.is_empty() && status.is_none();
        div()
            .id("go-to-all")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(ui(96.))
            .bg(cx.theme().overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(GoToAllEvent::Dismiss)),
            )
            .capture_key_down(cx.listener(Self::on_key))
            .child(
                v_flex()
                    .w(ui(760.))
                    .pb_2()
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius_lg)
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div().p_3().child(
                            Input::new(&self.query)
                                .id("go-to-all-query")
                                .aria_label("Ir para Tudo")
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    )
                    .map(|list| match self.comparing.clone() {
                        Some(title) => list.child(self.render_comparing(title, cx)),
                        None => list.child(self.render_filters(cx)),
                    })
                    .children(rows)
                    .when_some(status, |list, status| {
                        list.child(
                            div()
                                .id("go-to-all-status")
                                .aria_label(status)
                                .test_support()
                                .px_4()
                                .py_2()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(status),
                        )
                    })
                    .when(empty, |list| {
                        list.child(
                            div()
                                .px_4()
                                .py_2()
                                .text_color(cx.theme().muted_foreground)
                                .child("Nenhum resultado."),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> FileEntry {
        FileEntry { path: PathBuf::from("/s").join(path), label: path.to_owned().into() }
    }

    fn symbol(name: &str, kind: SymbolKind) -> Symbol {
        Symbol {
            name: name.to_owned(),
            kind,
            container: "Loja".to_owned(),
            path: PathBuf::from("/s/src/Pedido.cs"),
            line: 3,
            column: 4,
        }
    }

    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.label.as_ref()).collect()
    }

    #[test]
    fn everything_mixes_types_members_and_files() {
        let files = [file("src/PedidoServico.cs"), file("src/Outro.cs")];
        let symbols = [
            symbol("PedidoServico", SymbolKind::Class),
            symbol("ProcessarSaida()", SymbolKind::Method),
        ];
        let found = rows(&Query::parse("PS"), &files, &[], &symbols, Path::new("/s"));
        assert_eq!(labels(&found), ["PedidoServico", "PedidoServico.cs", "ProcessarSaida()"]);
        assert_eq!(found[0].bold, [0..1, 6..7]);
        assert_eq!(found[0].detail, "Loja · Pedido.cs");
        assert_eq!(found[1].detail, "src");
        assert_eq!(found[1].bold, [0..1, 6..7]);
    }

    #[test]
    fn filters_keep_one_kind() {
        let files = [file("src/PedidoServico.cs")];
        let symbols =
            [symbol("PedidoServico", SymbolKind::Class), symbol("Processar()", SymbolKind::Method)];
        let types = rows(&Query::parse("t:p"), &files, &[], &symbols, Path::new("/s"));
        assert_eq!(labels(&types), ["PedidoServico"]);
        let members = rows(&Query::parse("m:p"), &files, &[], &symbols, Path::new("/s"));
        assert_eq!(labels(&members), ["Processar()"]);
        let only_files = rows(&Query::parse("f:p"), &files, &[], &symbols, Path::new("/s"));
        assert_eq!(labels(&only_files), ["PedidoServico.cs"]);
    }

    #[test]
    fn recent_files_come_first_and_are_not_repeated() {
        let files = [file("a/Um.cs"), file("a/Dois.cs")];
        let recent = [file("a/Dois.cs")];
        let all = rows(&Query::parse(""), &files, &recent, &[], Path::new("/s"));
        assert_eq!(labels(&all), ["Dois.cs", "Um.cs"]);
        assert_eq!(all[0].kind, RowKind::Recent);
        let only_recent = rows(&Query::parse("r:"), &files, &recent, &[], Path::new("/s"));
        assert_eq!(labels(&only_recent), ["Dois.cs"]);
    }

    #[test]
    fn a_line_goes_to_the_current_file_or_to_the_chosen_one() {
        let line = rows(&Query::parse(":12:3"), &[], &[], &[], Path::new("/s"));
        assert_eq!((line[0].kind, line[0].position), (RowKind::Line, Some((11, 2))));
        let files = [file("Program.cs")];
        let in_file = rows(&Query::parse("prog:5"), &files, &[], &[], Path::new("/s"));
        assert_eq!(in_file[0].position, Some((4, 0)));
    }
}

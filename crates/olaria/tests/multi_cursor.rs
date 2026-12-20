//! Several cursors, block selection and Edit › Advanced in the code editor.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, ops::Range};

use common::Ui;
use gpui_kit::{
    ClipboardItem, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, component::input::InputHitArea, test::TestEventExt as _,
};
use olaria::views::editor::DocumentPanel;

impl Ui {
    /// A project with one file open, focused, with `marked` as its text: `|` is a cursor and
    /// `[` `]` a selection.
    fn edit(name: &str, marked: &str) -> Self {
        let mut ui = Self::new();
        fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
        let (text, _) = parse(marked);
        // The editor shows `\r\n` as `\n`; the positions are in what it shows.
        let (_, sels) = parse(&marked.replace("\r\n", "\n"));
        fs::write(ui.home.join(name), &text).unwrap();
        ui.open_solution(ui.home.join("Loja.csproj"));
        ui.double_click(name);
        ui.select(&sels);
        ui
    }

    fn document(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn select(&mut self, sels: &[Range<usize>]) {
        let document = self.document();
        self.with(|window, cx| {
            let editor = document.read(cx).editor().clone();
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor
                    .set_selections(sels.iter().map(|range| (range.clone(), false)).collect(), cx);
            });
        });
        self.settle();
    }

    fn select_one(&mut self, range: Range<usize>) {
        self.select(std::slice::from_ref(&range));
    }

    /// The text with the cursors and selections marked.
    fn marked(&mut self) -> String {
        let document = self.document();
        self.with(|_, cx| {
            let document = document.read(cx);
            let ranges = document.selections(cx).iter().map(|sel| sel.range()).collect::<Vec<_>>();
            render(&document.text(cx), &ranges)
        })
    }

    /// A point on screen where a click puts the cursor at `offset`.
    fn point_at(&mut self, offset: usize) -> Point<Pixels> {
        let document = self.document();
        self.with(|_, cx| {
            let editor = document.read(cx).editor().read(cx);
            let bounds = editor.range_to_bounds(&(offset..offset + 1)).unwrap();
            (-40..40)
                .map(|step| {
                    let x = bounds.left() + gpui_kit::px(step as f32 / 2.);
                    gpui_kit::point(x, bounds.center().y)
                })
                .find(|point| {
                    let hit = editor.hit_test(*point).map(|hit| hit.area);
                    matches!(hit, Some(InputHitArea::Text { offset: at, .. }) if at == offset)
                })
                .unwrap()
        })
    }

    /// Presses and releases the mouse with these keys held, dragging from one offset to another.
    fn mouse(&mut self, modifiers: Modifiers, from: usize, to: usize) {
        let (start, end) = (self.point_at(from), self.point_at(to));
        self.with(|window, cx| {
            let button = MouseButton::Left;
            let at = |position| MouseDownEvent {
                button,
                position,
                modifiers,
                click_count: 1,
                ..Default::default()
            };
            window.pointer_move(start, None, cx);
            window.dispatch_event(PlatformInput::MouseDown(at(start)), cx);
            if from != to {
                let pressed = Some(button);
                let event =
                    gpui_kit::MouseMoveEvent { position: end, pressed_button: pressed, modifiers };
                window.dispatch_event(PlatformInput::MouseMove(event), cx);
            }
            let up = MouseUpEvent { button, position: end, modifiers, click_count: 1 };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        self.settle();
    }
}

fn parse(marked: &str) -> (String, Vec<Range<usize>>) {
    let mut text = String::new();
    let mut sels = Vec::new();
    let mut start = None;
    for char in marked.chars() {
        match char {
            '|' => sels.push(text.len()..text.len()),
            '[' => start = Some(text.len()),
            ']' => sels.push(start.take().unwrap()..text.len()),
            _ => text.push(char),
        }
    }
    (text, sels)
}

fn render(text: &str, ranges: &[Range<usize>]) -> String {
    let mut marks: Vec<(usize, char)> = Vec::new();
    for range in ranges {
        match range.is_empty() {
            true => marks.push((range.start, '|')),
            false => marks.extend([(range.start, '['), (range.end, ']')]),
        }
    }
    marks.sort();
    let mut result = String::new();
    let mut at = 0;
    for (offset, mark) in marks {
        result.push_str(&text[at..offset]);
        result.push(mark);
        at = offset;
    }
    result + &text[at..]
}

fn alt() -> Modifiers {
    Modifiers { alt: true, ..Default::default() }
}

#[test]
fn typing_deleting_and_arrows_act_on_every_cursor() {
    let mut ui = Ui::edit("A.cs", "|a\n|b\n|c\n");
    ui.type_text("x");
    assert_eq!(ui.marked(), "x|a\nx|b\nx|c\n");
    ui.press("backspace");
    ui.press("right");
    assert_eq!(ui.marked(), "a|\nb|\nc|\n");
    ui.type_text(";");
    assert_eq!(ui.marked(), "a;|\nb;|\nc;|\n");
}

#[test]
fn pasting_as_many_lines_as_cursors_gives_one_line_to_each() {
    let mut ui = Ui::edit("A.cs", "a = |;\nb = |;\n");
    ui.with(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("1\n2\n".into())));
    ui.press("ctrl-v");
    assert_eq!(ui.marked(), "a = 1|;\nb = 2|;\n");
}

#[test]
fn alt_and_ctrl_alt_click_add_cursors_and_alt_drag_selects_a_block() {
    let mut ui = Ui::edit("A.cs", "|abcd\nefgh\nijkl\n");
    ui.mouse(alt(), 7, 7);
    assert_eq!(ui.marked(), "|abcd\nef|gh\nijkl\n");
    ui.mouse(Modifiers { control: true, alt: true, ..Default::default() }, 12, 12);
    assert_eq!(ui.marked(), "|abcd\nef|gh\nij|kl\n");

    // Alt+drag from column 1 of the first line to column 3 of the third: a block.
    ui.mouse(alt(), 1, 13);
    assert_eq!(ui.marked(), "a[bc]d\ne[fg]h\ni[jk]l\n");
    ui.shot("201-selecao-em-bloco");
    ui.type_text("-");
    assert_eq!(ui.marked(), "a-|d\ne-|h\ni-|l\n");
}

#[test]
fn shift_alt_arrows_select_a_block_from_the_keyboard() {
    let mut ui = Ui::edit("A.cs", "a|bcd\nefgh\n");
    ui.press("shift-alt-down");
    ui.press("shift-alt-right");
    ui.press("shift-alt-right");
    assert_eq!(ui.marked(), "a[bc]d\ne[fg]h\n");
}

#[test]
fn occurrences_are_added_skipped_and_removed() {
    let mut ui = Ui::edit("A.cs", "var to|tal = 1;\ntotal += subtotal;\nUse(total);\n");
    ui.press("shift-alt-.");
    assert_eq!(ui.marked(), "var [total] = 1;\ntotal += subtotal;\nUse(total);\n");
    ui.press("shift-alt-.");
    assert_eq!(ui.marked(), "var [total] = 1;\n[total] += subtotal;\nUse(total);\n");
    // Ctrl+K, Ctrl+D skips the last one in favor of the next; "subtotal" is not the same word.
    ui.press("ctrl-k ctrl-d");
    assert_eq!(ui.marked(), "var [total] = 1;\ntotal += subtotal;\nUse([total]);\n");
    ui.press("shift-alt-,");
    assert_eq!(ui.marked(), "var [total] = 1;\ntotal += subtotal;\nUse(total);\n");

    ui.press("shift-alt-;");
    assert_eq!(ui.marked(), "var [total] = 1;\n[total] += subtotal;\nUse([total]);\n");
    ui.press("escape");
    assert_eq!(ui.selections_count(), 1);
}

#[test]
fn line_commands_from_the_keyboard() {
    let mut ui = Ui::edit("A.cs", "a|\nb\nc\n");
    ui.press("ctrl-d");
    assert_eq!(ui.marked(), "a\na|\nb\nc\n");
    ui.press("alt-down");
    ui.press("alt-down");
    assert_eq!(ui.marked(), "a\nb\nc\na|\n");
    ui.press("alt-up");
    assert_eq!(ui.marked(), "a\nb\na|\nc\n");
    ui.press("ctrl-shift-l");
    assert_eq!(ui.marked(), "a\nb\n|c\n");
    ui.press("ctrl-enter");
    assert_eq!(ui.marked(), "a\nb\n|\nc\n");
    ui.type_text("x");
    ui.press("ctrl-shift-enter");
    assert_eq!(ui.marked(), "a\nb\nx\n|\nc\n");
    ui.press("ctrl-shift-u");
    ui.press("shift-alt-l shift-alt-j");
    assert_eq!(ui.marked(), "a\nb\nx\n|c\n");
}

#[test]
fn ctrl_x_without_a_selection_cuts_the_line_and_pastes_it_above() {
    let mut ui = Ui::edit("A.cs", "a\nb|b\nc\n");
    ui.press("ctrl-x");
    assert_eq!(ui.marked(), "a\n|c\n");
    ui.press("down");
    ui.press("ctrl-v");
    assert_eq!(ui.marked(), "a\nc\nbb\n|");
    // With a selection, Ctrl+X cuts only it.
    ui.select_one(0..1);
    ui.press("ctrl-x");
    assert_eq!(ui.marked(), "|\nc\nbb\n");
}

#[test]
fn case_and_comments() {
    let mut ui = Ui::edit("A.cs", "    if (ok)\n    {\n        [Run]();\n    }\n");
    ui.press("ctrl-shift-u");
    assert_eq!(ui.marked(), "    if (ok)\n    {\n        [RUN]();\n    }\n");
    ui.press("ctrl-u");
    ui.select_one(0..39);
    ui.press("ctrl-k ctrl-c");
    assert_eq!(ui.marked(), "[    // if (ok)\n    // {\n    //     run();\n    // }\n]");
    ui.press("ctrl-k ctrl-u");
    assert_eq!(ui.marked(), "[    if (ok)\n    {\n        run();\n    }\n]");
    ui.press("ctrl-k ctrl-/");
    ui.press("ctrl-k ctrl-/");
    assert_eq!(ui.marked(), "[    if (ok)\n    {\n        run();\n    }\n]");
}

#[test]
fn comments_follow_the_language() {
    let mut ui = Ui::edit("ci.yml", "[a: 1\nb: 2]\n");
    ui.press("ctrl-k ctrl-c");
    assert_eq!(ui.marked(), "[# a: 1\n# b: 2]\n");

    let mut ui = Ui::edit("Pacotes.props", "  <A />|\n");
    ui.press("ctrl-k ctrl-c");
    assert_eq!(ui.marked(), "  <!-- <A /> -->|\n");
    ui.press("ctrl-shift-/");
    assert_eq!(ui.marked(), "  <A />|\n");
}

#[test]
fn each_command_is_one_undo_step_and_keeps_crlf_and_tabs() {
    let mut ui = Ui::edit("A.cs", "\tum|\r\n\tdois|\r\n");
    ui.type_text("!");
    ui.press("ctrl-k ctrl-c");
    assert_eq!(ui.marked(), "\t// um!|\n\t// dois!|\n");
    ui.press("ctrl-z");
    // The kit puts back only the main cursor of a replacement.
    assert_eq!(ui.document_text(), "\tum!\n\tdois!\n");
    ui.press("ctrl-s");
    let saved = fs::read_to_string(ui.home.join("A.cs")).unwrap();
    assert_eq!(saved, "\tum!\r\n\tdois!\r\n");
}

impl Ui {
    fn document_text(&mut self) -> String {
        let document = self.document();
        self.with(|_, cx| document.read(cx).text(cx).to_string())
    }

    fn selections_count(&mut self) -> usize {
        let document = self.document();
        self.with(|_, cx| document.read(cx).selections(cx).len())
    }
}

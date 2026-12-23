//! Code snippets and the clipboard history (OLARIA-036).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, ops::Range};

use common::Ui;
use gpui_kit::Entity;
use olaria::{integrations::snippets::Snippets, views::editor::DocumentPanel};

impl Ui {
    /// A project with one C# file open, focused, with `|` as the cursor and `[` `]` a selection.
    fn edit(marked: &str) -> Self {
        let mut ui = Self::new();
        fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
        let (text, sels) = parse(marked);
        fs::write(ui.home.join("Pedido.cs"), &text).unwrap();
        ui.open_solution(ui.home.join("Loja.csproj"));
        ui.double_click("Pedido.cs");
        let document = ui.document();
        ui.with(|window, cx| {
            let editor = document.read(cx).editor().clone();
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor
                    .set_selections(sels.iter().map(|range| (range.clone(), false)).collect(), cx);
            });
        });
        ui.settle();
        ui
    }

    fn document(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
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

    fn typed(&mut self, text: &str) {
        self.type_text(text);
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

#[test]
fn tab_after_a_shortcut_expands_it_and_goes_through_the_fields() {
    let mut ui = Ui::edit("public class Pedido\n{\n    prop|\n}\n");
    ui.press("tab");
    assert_eq!(
        ui.marked(),
        "public class Pedido\n{\n    public [int] MyProperty { get; set; }\n}\n"
    );
    ui.typed("string");
    ui.press("tab");
    assert_eq!(
        ui.marked(),
        "public class Pedido\n{\n    public string [MyProperty] { get; set; }\n}\n"
    );
    ui.typed("Cliente");
    ui.shot("260-trecho-prop");
    // Shift+Tab goes back, and Tab after the last field goes around to the first.
    ui.press("shift-tab");
    assert_eq!(
        ui.marked(),
        "public class Pedido\n{\n    public [string] Cliente { get; set; }\n}\n"
    );
    ui.press("enter");
    assert_eq!(
        ui.marked(),
        "public class Pedido\n{\n    public string Cliente { get; set; }|\n}\n"
    );
    // Out of the snippet, Tab indents again.
    ui.press("tab");
    assert!(ui.marked().contains("{ get; set; }    |"), "{}", ui.marked());
}

#[test]
fn typing_in_a_field_changes_its_copies() {
    let mut ui = Ui::edit("class Loja\n{\n    void Somar()\n    {\n        for|\n    }\n}\n");
    ui.press("tab");
    assert_eq!(
        ui.marked(),
        "class Loja\n{\n    void Somar()\n    {\n        for (int [i] = 0; [i] < length; [i]++)\n        {\n             \n        }\n    }\n}\n"
    );
    ui.typed("n");
    ui.press("tab");
    assert_eq!(
        ui.marked(),
        "class Loja\n{\n    void Somar()\n    {\n        for (int n = 0; n < [length]; n++)\n        {\n             \n        }\n    }\n}\n"
    );
    // Esc leaves the snippet with the cursor after the field.
    ui.press("escape");
    ui.typed("x");
    assert!(ui.marked().contains("n < lengthx|; n++"), "{}", ui.marked());
}

#[test]
fn surround_with_wraps_the_selected_lines() {
    let mut ui = Ui::edit(
        "class Loja\n{\n    void Salvar()\n    {\n[        Gravar();\n        Avisar();\n]    }\n}\n",
    );
    ui.press("ctrl-k ctrl-s");
    assert!(ui.shows("Envolver com:"));
    ui.typed("try");
    ui.shot("261-envolver-com");
    ui.press("enter");
    assert!(!ui.shows("Envolver com:"));
    assert_eq!(
        ui.marked(),
        "class Loja\n{\n    void Salvar()\n    {\n        try\n        {\n            Gravar();\n            Avisar();\n        }\n        catch ([Exception])\n        {\n            \n            throw;\n        }\n    }\n}\n"
    );
}

#[test]
fn insert_snippet_lists_them_and_adds_the_usings() {
    let mut ui = Ui::edit("namespace Loja.Testes;\n\n|\n");
    ui.press("ctrl-k ctrl-x");
    assert!(ui.shows("Inserir trecho:"));
    ui.typed("testc");
    ui.press("enter");
    let text = ui.marked();
    assert!(
        text.starts_with(
            "using Microsoft.VisualStudio.TestTools.UnitTesting;\n\nnamespace Loja.Testes;"
        ),
        "{text}"
    );
    assert!(text.contains("[TestClass]"), "{text}");
    // Esc closes the list without inserting.
    ui.press("escape");
    ui.press("ctrl-k ctrl-x");
    ui.press("escape");
    assert!(!ui.shows("Inserir trecho:"));
}

#[test]
fn the_manager_shows_the_snippets_and_the_users_folder() {
    let mut ui = Ui::edit("|");
    let folder = ui.home.parent().unwrap().join("config/snippets/csharp");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("log.snippet"),
        r#"<?xml version="1.0" encoding="utf-8"?>
<CodeSnippets xmlns="http://schemas.microsoft.com/VisualStudio/2005/CodeSnippet">
  <CodeSnippet Format="1.0.0">
    <Header>
      <Title>Registrar no log</Title>
      <Shortcut>log</Shortcut>
      <Description>Escreve uma linha no log da loja.</Description>
      <Author>Loja</Author>
      <SnippetTypes><SnippetType>Expansion</SnippetType></SnippetTypes>
    </Header>
    <Snippet>
      <Code Language="csharp"><![CDATA[_logger.LogInformation("$end$");]]></Code>
    </Snippet>
  </CodeSnippet>
</CodeSnippets>
"#,
    )
    .unwrap();
    ui.with(|_, cx| Snippets::refresh(cx));
    ui.press("ctrl-k ctrl-b");
    assert!(ui.shows("Gerenciador de trechos de código"));
    // Olaria's folder closes, like a folder of the tree, to reach the user's.
    ui.click("Olaria");
    ui.click("Registrar no log");
    assert!(ui.shows("Escreve uma linha no log da loja."));
    ui.shot("262-gerenciador-de-trechos");
    ui.click("Fechar");
    // The user's snippet expands like the built-in ones.
    ui.typed("log");
    ui.press("tab");
    assert_eq!(ui.marked(), "_logger.LogInformation(\"|\");");
}

#[test]
fn clipboard_history_pastes_an_older_copy() {
    let mut ui = Ui::edit("[Gravar();]\nAvisar();\n");
    ui.press("ctrl-c");
    let document = ui.document();
    ui.with(|_, cx| {
        let editor = document.read(cx).editor().clone();
        editor.update(cx, |editor, cx| editor.set_selections(vec![(10..19, false)], cx));
    });
    ui.press("ctrl-c");
    ui.with(|_, cx| {
        let editor = document.read(cx).editor().clone();
        editor.update(cx, |editor, cx| editor.set_selections(vec![(20..20, false)], cx));
    });
    ui.press("ctrl-shift-v");
    assert!(ui.shows("Histórico da área de transferência:"));
    ui.shot("263-historico-copias");
    ui.press("down");
    ui.press("enter");
    assert_eq!(ui.marked(), "Gravar();\nAvisar();\nGravar();|");
    // The pasted copy goes back to the top, and Ctrl+V pastes it again.
    ui.press("ctrl-v");
    assert_eq!(ui.marked(), "Gravar();\nAvisar();\nGravar();Gravar();|");
}

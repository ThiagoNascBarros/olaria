//! Editors of JSON, YAML, XML and Markdown (OLARIA-039).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::Path};

use common::Ui;
use gpui_kit::{
    Entity,
    test::{TestEventExt as _, TestWindowExt as _},
};
use olaria::{
    actions::{FormatDocument, ShowMarkdownPreview},
    views::editor::{DocumentPanel, EditorEvent},
};

const APPSETTINGS: &str = "{\n  \"Logging\": {\n    \n  },\n  \"AllowedHosts\": \"*\"\n}\n";

const LAUNCH: &str = "{\n  \"profiles\": {\n    \"Api\": {\n      \"commandName\": \"Rodar\",\n      \"launchBrowser\": true\n    }\n  }\n}\n";

const WORKFLOW: &str = "name: CI\non: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    stepz:\n      - run: dotnet test\n";

const PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    \n  </PropertyGroup>\n</Project>\n";

const README: &str = "# Loja\n\nAPI da **loja**, em C#.\n\n## Como rodar\n\n- `dotnet run`\n- abra o navegador\n\n## Licença\n\nMIT\n";

impl Ui {
    fn open_shop() -> Self {
        let mut ui = Self::new();
        let home = ui.home.clone();
        fs::write(home.join("Loja.csproj"), PROJECT).unwrap();
        fs::write(home.join("appsettings.json"), APPSETTINGS).unwrap();
        fs::create_dir_all(home.join("Properties")).unwrap();
        fs::write(home.join("Properties/launchSettings.json"), LAUNCH).unwrap();
        fs::create_dir_all(home.join(".github/workflows")).unwrap();
        fs::write(home.join(".github/workflows/ci.yml"), WORKFLOW).unwrap();
        fs::write(home.join("README.md"), README).unwrap();
        ui.open_solution(home.join("Loja.csproj"));
        ui
    }

    fn open_file(&mut self, relative: &str) {
        let path = self.home.join(relative);
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenFile(path)));
        });
        self.settle();
        let name = Path::new(relative).file_name().unwrap().to_string_lossy().into_owned();
        self.wait_until("o arquivo abrir", |ui| ui.active_name() == name);
    }

    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn active_name(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            let Some(active) = editor.active() else { return String::new() };
            let path = active.read(cx).document().path();
            path.file_name().unwrap().to_string_lossy().into_owned()
        })
    }

    fn text(&mut self) -> String {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).text(cx).to_string())
    }

    fn go_to(&mut self, line: u32, column: u32) {
        let panel = self.panel();
        self.with(|window, cx| {
            panel.update(cx, |panel, cx| panel.go_to((line, column), window, cx));
        });
        self.settle();
    }

    /// The messages of the wavy lines, with their line (from 0).
    fn diagnostics(&mut self) -> Vec<(u32, String)> {
        let panel = self.panel();
        self.with(|_, cx| {
            let editor = panel.read(cx).editor().read(cx);
            let Some(set) = editor.diagnostics() else { return Vec::new() };
            set.iter()
                .map(|entry| {
                    (entry.diagnostic.range.start.line, entry.diagnostic.message.to_string())
                })
                .collect()
        })
    }

    fn completions(&mut self) -> Vec<String> {
        let panel = self.panel();
        self.with(|_, cx| {
            let menu = panel.read(cx).editor().read(cx).completion_menu_state();
            match menu.open {
                true => menu.items.iter().map(|item| item.label.clone()).collect(),
                false => Vec::new(),
            }
        })
    }

    /// Rests the pointer on a spot of the text, until its message shows.
    fn rest_pointer(&mut self, x: f32, y: f32) {
        let spot = gpui_kit::point(gpui_kit::px(x), gpui_kit::px(y));
        self.with(|window, cx| window.pointer_move(spot, None, cx));
        // The message waits for the pointer to rest a moment.
        let mut rounds = 0;
        self.wait_until("a mensagem", |_| {
            rounds += 1;
            rounds > 10
        });
    }

    fn input(&mut self, text: &str) {
        self.with(|window, cx| window.input(text, cx));
        self.settle();
    }
}

#[test]
fn json_completes_from_the_schema_and_shows_errors() {
    let mut ui = Ui::open_shop();
    ui.open_file("appsettings.json");
    assert!(ui.shows("Esquema: appsettings.json (SchemaStore)"));

    // Inside "Logging", the schema offers "LogLevel".
    ui.go_to(2, 4);
    ui.input("\"");
    ui.wait_until("as sugestões do esquema", |ui| {
        ui.completions().contains(&"LogLevel".to_owned())
    });
    ui.input("Log");
    ui.wait_until("o filtro", |ui| {
        ui.completions().first().is_some_and(|first| first == "LogLevel")
    });
    ui.park_pointer();
    ui.shot("290-json-esquema");
    ui.press("enter");
    ui.wait_until("a propriedade inserida", |ui| ui.text().contains("\"LogLevel\": "));

    // Without a value, a syntax error; a number is the wrong type for the schema.
    ui.wait_until("o erro de sintaxe", |ui| {
        ui.diagnostics().iter().any(|(line, message)| *line == 3 && message == "Falta um valor.")
    });
    ui.input("1");
    ui.wait_until("o aviso do esquema", |ui| {
        let found = ui.diagnostics();
        found
            .iter()
            .any(|(line, message)| *line == 2 && message == "Tipo errado: era esperado objeto.")
            && !found.iter().any(|(_, message)| message == "Falta um valor.")
    });

    // "Nenhum" in the schema bar: only syntax counts.
    ui.click("Esquema: appsettings.json (SchemaStore)");
    ui.click("Nenhum");
    ui.wait_until("sem esquema", |ui| ui.diagnostics().is_empty());
    assert!(ui.shows("Esquema: Nenhum"));

    // Formatting keeps the content.
    ui.act(FormatDocument);
    assert_eq!(
        ui.text(),
        "{\n    \"Logging\": {\n        \"LogLevel\": 1\n    },\n    \"AllowedHosts\": \"*\"\n}\n"
    );
}

#[test]
fn launch_settings_warns_on_the_right_line() {
    let mut ui = Ui::open_shop();
    ui.open_file("Properties/launchSettings.json");
    ui.wait_until("o aviso do valor", |ui| {
        ui.diagnostics()
            .iter()
            .any(|(line, message)| *line == 3 && message.starts_with("Valor não permitido"))
    });
    ui.go_to(3, 23);
    ui.rest_pointer(263., 204.);
    ui.shot("291-json-erro-esquema");
}

#[test]
fn project_file_completes_msbuild_and_closes_tags() {
    let mut ui = Ui::open_shop();
    ui.open_file("Loja.csproj");
    ui.go_to(2, 4);
    ui.input("<");
    ui.input("Nu");
    ui.wait_until("as propriedades do MSBuild", |ui| {
        ui.completions().contains(&"Nullable".to_owned())
    });
    ui.park_pointer();
    ui.shot("292-csproj-completar");
    ui.press("enter");
    ui.wait_until("a propriedade escolhida", |ui| ui.text().contains("<Nullable\n"));
    // ">" closes the tag, with the cursor between.
    ui.input(">");
    ui.wait_until("a tag fechada", |ui| ui.text().contains("<Nullable></Nullable>"));
    ui.input("en");
    ui.wait_until("os valores", |ui| ui.completions().contains(&"enable".to_owned()));
    ui.press("enter");
    ui.wait_until("o valor", |ui| ui.text().contains("<Nullable>enable</Nullable>"));

    // A badly formed file shows where.
    ui.press("ctrl-end");
    ui.input("\n<ItemGroup");
    ui.wait_until("o erro de XML", |ui| {
        ui.diagnostics().iter().any(|(_, message)| message.starts_with("XML mal formado"))
    });
}

#[test]
fn workflow_checked_by_the_embedded_schema() {
    let mut ui = Ui::open_shop();
    ui.open_file(".github/workflows/ci.yml");
    assert!(ui.shows("Esquema: GitHub Actions (SchemaStore)"));
    ui.wait_until("o aviso do esquema", |ui| {
        ui.diagnostics().iter().any(|(_, message)| message.contains("stepz"))
    });
    ui.rest_pointer(126., 243.);
    ui.shot("293-yaml-actions");
    // Fixing it takes the warning away.
    ui.go_to(5, 9);
    ui.press("backspace");
    ui.input("s");
    ui.wait_until("sem avisos", |ui| ui.diagnostics().is_empty());
}

#[test]
fn markdown_preview_side_by_side_follows_the_text() {
    let mut ui = Ui::open_shop();
    ui.open_file("README.md");
    ui.act(ShowMarkdownPreview);
    let workspace = ui.workspace.clone();
    let preview = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        let panel = editor.active().unwrap().clone();
        editor.markdown_preview(&panel, cx)
    });
    let preview = preview.expect("a prévia abriu");
    ui.wait_until("a prévia", |ui| {
        ui.with(|_, cx| preview.read(cx).text(cx).contains("Como rodar"))
    });
    // The editor keeps the focus: typing goes to the text and the preview follows.
    ui.press("ctrl-end");
    ui.input("\nFeito na Olaria.\n");
    ui.wait_until("a prévia atualizada", |ui| {
        ui.with(|_, cx| preview.read(cx).text(cx).contains("Feito na Olaria."))
    });
    // Bold from the bar, on the selection.
    ui.go_to(0, 2);
    ui.press("shift-end");
    ui.click("Negrito");
    assert!(ui.text().starts_with("# **Loja**\n"), "{}", ui.text());
    ui.park_pointer();
    let mut rounds = 0;
    ui.wait_until("a prévia redesenhar", |_| {
        rounds += 1;
        rounds > 3
    });
    ui.shot("294-markdown-previa");
}

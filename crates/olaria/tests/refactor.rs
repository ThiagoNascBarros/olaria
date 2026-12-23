//! "Visualizar alterações" and the rename field (OLARIA-043) without a language server, and the
//! refactorings with Roslyn: `cargo test -p olaria --test refactor -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{cell::RefCell, fs, path::Path, rc::Rc};

use common::Ui;
use gpui_kit::{Entity, Subscription, component::dock::DockPlacement, px};
use olaria::{
    actions::Refactor,
    integrations::language::LanguageStatus,
    views::editor::{
        DocumentEvent, DocumentPanel, RefactorPreview, RefactorPreviewEvent, RefactorRequest,
    },
};
use olaria_core::{
    dotnet::Dotnet,
    editing::edits::PositionEdit,
    language::{
        edit_plan::{Draft, EditPlan, Operation},
        refactoring::Refactoring,
    },
};

fn plan(folder: &Path) -> EditPlan {
    let edit =
        |line, text: &str| PositionEdit { range: (line, 0)..(line, 1), new_text: text.into() };
    let at = |name: &str| folder.join(name);
    let mut draft = Draft::default();
    let operations = vec![
        Operation::Edit(at("Venda.cs"), vec![edit(0, "A"), edit(4, "E")]),
        Operation::Create(at("IVenda.cs")),
        Operation::Edit(at("IVenda.cs"), vec![edit(0, "interface IVenda;\n")]),
    ];
    let read = |path: &Path| path.ends_with("Venda.cs").then(|| "a\nb\nc\nd\ne\n".to_owned());
    draft.run(operations, read).unwrap();
    draft.plan()
}

type Events = Rc<RefCell<Vec<RefactorPreviewEvent>>>;

fn open(ui: &mut Ui, folder: &Path) -> (Entity<RefactorPreview>, Events, Subscription) {
    let plan = plan(folder);
    let events = Events::default();
    let seen = events.clone();
    let workspace = ui.workspace.clone();
    let opened = ui.with(|window, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| {
            editor.show_refactor_preview("Extrair Interface", plan, window, cx);
        });
        let panel = editor.read(cx).refactor_preview().unwrap().clone();
        let subscription = cx.subscribe(&panel, move |_, event: &RefactorPreviewEvent, _| {
            seen.borrow_mut().push(event.clone());
        });
        (panel, subscription)
    });
    ui.settle();
    (opened.0, events, opened.1)
}

#[test]
fn only_what_is_ticked_is_applied() {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine();\n");
    let (panel, events, _following) = open(&mut ui, &folder);
    assert_eq!(ui.with(|_, cx| panel.read(cx).plan().count()), (3, 3));
    ui.shot("prova-previa");

    // Down from IVenda.cs, its creation, Venda.cs and its first change, which Space unticks.
    ui.press("down down down space");
    ui.settle();
    assert_eq!(ui.with(|_, cx| panel.read(cx).plan().count()), (2, 3));
    // Space on a file ticks all that is in it, and again clears it.
    ui.press("up space");
    ui.settle();
    assert_eq!(ui.with(|_, cx| panel.read(cx).plan().count()), (3, 3));
    ui.click("Aplicar IVenda.cs");
    ui.settle();
    assert_eq!(ui.with(|_, cx| panel.read(cx).plan().count()), (2, 3));
    // Folded, its changes are not in the way of the arrows.
    ui.press("left down");
    ui.settle();
    ui.press("escape");
    ui.settle();
    assert_eq!(events.borrow_mut().pop(), Some(RefactorPreviewEvent::Cancel));
    let workspace = ui.workspace.clone();
    let closed =
        ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).refactor_preview().is_none());
    assert!(closed);
}

#[test]
fn applying_hands_over_the_ticked_changes() {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine();\n");
    fs::write(folder.join("Venda.cs"), "a\r\nb\r\nc\r\nd\r\ne\r\n").unwrap();
    let (_, events, _following) = open(&mut ui, &folder);
    ui.press("down down down space");
    ui.settle();
    ui.click("Aplicar");
    ui.wait_until("os arquivos mudarem", |_| folder.join("IVenda.cs").exists());
    let Some(RefactorPreviewEvent::Apply(plan)) = events.borrow_mut().pop() else { panic!() };
    assert_eq!(plan.count(), (2, 2));
    ui.settle();
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(read("Venda.cs"), "a\r\nb\r\nc\r\nd\r\nE\r\n");
    assert_eq!(read("IVenda.cs"), "interface IVenda;\r\n");
    ui.wait_until("o arquivo novo aparecer na árvore", |ui| ui.shows("IVenda.cs"));
}

/// A file that changed after the preview leaves everything as it was.
#[test]
fn a_late_change_applies_nothing() {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine();\n");
    fs::write(folder.join("Venda.cs"), "outro\n").unwrap();
    let (_, _, _following) = open(&mut ui, &folder);
    ui.click("Aplicar");
    ui.settle();
    std::thread::sleep(std::time::Duration::from_millis(200));
    ui.settle();
    assert!(!folder.join("IVenda.cs").exists());
    assert_eq!(fs::read_to_string(folder.join("Venda.cs")).unwrap(), "outro\n");
}

#[test]
fn the_field_renames_in_place() {
    let (mut ui, folder) = Ui::open_console("var pedido = 1;\n");
    let program = folder.join("Program.cs");
    let requests: Rc<RefCell<Vec<RefactorRequest>>> = Rc::default();
    let seen = requests.clone();
    let workspace = ui.workspace.clone();
    let (panel, _following) = ui.with(|window, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        let panel = editor.read(cx).find(&program, cx).unwrap();
        let following = cx.subscribe(&panel, move |_, event: &DocumentEvent, _| {
            if let DocumentEvent::Refactor(request) = event {
                seen.borrow_mut().push(request.clone());
            }
        });
        panel.update(cx, |panel, cx| panel.start_rename_at(4, window, cx));
        (panel, following)
    });
    ui.settle();
    assert!(ui.shows("Renomear pedido"));
    ui.press("escape");
    ui.settle();
    assert!(!ui.shows("Renomear pedido"));

    ui.with(|window, cx| panel.update(cx, |panel, cx| panel.start_rename(window, cx)));
    ui.settle();
    ui.type_text("venda");
    ui.shot("prova-renomear");
    ui.press("shift-enter");
    ui.settle();
    let expected = RefactorRequest::Rename { name: "venda".into(), preview: true };
    assert_eq!(*requests.borrow(), [expected]);
    // The code has the focus again.
    ui.type_text("x");
    let text = ui.with(|_, cx| panel.read(cx).text(cx));
    assert_eq!(&*text, "var xpedido = 1;\n");
}

const VENDA: &str = "namespace Loja;\n\npublic class Venda\n{\n    public decimal total;\n\n    \
                     public decimal Fechar(decimal taxa)\n    {\n        var bruto = total * 2;\n        \
                     var liquido = bruto - taxa;\n        Console.WriteLine(liquido);\n        \
                     return liquido * 1.5m;\n    }\n}\n\npublic class Cupom\n{\n    \
                     public string Codigo = \"x\";\n}\n";
/// Closed, and with the line endings of Windows.
const CAIXA: &str = "namespace Loja;\r\n\r\npublic class Caixa\r\n{\r\n    // à parte\r\n    \
                     public decimal Ver(Venda venda) => venda.total   + 1;\r\n}\r\n";

struct Shop {
    ui: Ui,
    folder: std::path::PathBuf,
}

impl Shop {
    fn open() -> Self {
        let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
        let folder = ui.home.join("Loja");
        fs::create_dir_all(folder.join("Modelos")).unwrap();
        let files = [
            (
                "Loja.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0\
                 </TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup></Project>",
            ),
            ("Venda.cs", VENDA),
            ("Caixa.cs", CAIXA),
            ("Modelos/Nota.cs", "namespace Loja;\n\npublic class Nota { }\n"),
        ];
        for (name, text) in files {
            fs::write(folder.join(name), text).unwrap();
        }
        ui.open_solution(folder.join("Loja.csproj"));
        let mut shop = Self { ui, folder };
        shop.ui.double_click("Venda.cs");
        let workspace = shop.ui.workspace.clone();
        shop.ui.wait_seconds(240, "o servidor de C# ficar pronto", |ui| {
            ui.with(|_, cx| workspace.read(cx).language_status(cx) == Some(LanguageStatus::Ready))
        });
        shop
    }

    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.ui.workspace.clone();
        self.ui
            .with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn text(&mut self) -> String {
        let panel = self.panel();
        self.ui.with(|_, cx| panel.read(cx).text(cx).to_string())
    }

    fn disk(&self, name: &str) -> String {
        fs::read_to_string(self.folder.join(name)).unwrap()
    }

    /// Selects the first `text` of the active tab and waits for the server to offer something.
    fn select(&mut self, text: &str) {
        let at = self.text().find(text).unwrap();
        self.select_range(at..at + text.len());
    }

    fn select_range(&mut self, range: std::ops::Range<usize>) {
        let panel = self.panel();
        self.ui.with(|window, cx| {
            let editor = panel.read(cx).editor().clone();
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.set_selected_range(range, cx);
            });
        });
        self.ui.settle();
        self.ui.wait_until("o servidor dizer o que oferece", |ui| {
            ui.with(|_, cx| panel.read(cx).refactorings() != Refactoring::ALL)
        });
    }

    fn offered(&mut self) -> Vec<Refactoring> {
        let panel = self.panel();
        self.ui.with(|_, cx| panel.read(cx).refactorings())
    }

    /// Names of the files in the preview.
    fn previewed(&mut self) -> Vec<String> {
        let workspace = self.ui.workspace.clone();
        self.ui.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            let files = editor.refactor_preview().map(|it| it.read(cx).plan().files.clone());
            let names = files.unwrap_or_default().into_iter();
            names.map(|it| it.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
        })
    }

    /// The new tab's size is what lets the preview's rows be clicked.
    fn wait_preview(&mut self, files: &[&str]) {
        self.ui.wait_until("a prévia abrir", |ui| ui.shows("Aplicar"));
        assert_eq!(self.previewed(), files);
        let workspace = self.ui.workspace.clone();
        self.ui.with(|window, cx| {
            workspace.read(cx).editor().unwrap().clone().update(cx, |editor, cx| {
                editor.resize_dock(DockPlacement::Bottom, px(330.), window, cx);
            });
        });
        self.ui.settle();
    }
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn refactors_with_the_server() {
    let mut shop = Shop::open();

    // Extract a method and name it; one Ctrl+Z for the name and another for the method.
    let lines = "var bruto = total * 2;\n        var liquido = bruto - taxa;\n        \
                 Console.WriteLine(liquido);";
    shop.select(lines);
    assert_eq!(shop.offered(), [Refactoring::ExtractMethod]);
    shop.ui.click("Editar");
    shop.ui.hover("Refatorar");
    shop.ui.shot("420-menu-refatorar");
    shop.ui.press("escape escape");
    shop.select(lines);
    shop.ui.press("ctrl-r ctrl-m");
    shop.ui.wait_until("o nome novo abrir para renomear", |ui| ui.shows("Renomear NewMethod"));
    let extracted = shop.text();
    assert!(
        extracted.contains("decimal liquido = NewMethod(taxa);\n        return"),
        "{extracted}"
    );
    shop.ui.shot("421-extrair-metodo");
    shop.ui.type_text("Calcular");
    shop.ui.press("enter");
    let panel = shop.panel();
    shop.ui.wait_until("o método mudar de nome", |ui| {
        ui.with(|_, cx| panel.read(cx).text(cx).matches("Calcular(").count() == 2)
    });
    shop.ui.press("ctrl-z");
    assert_eq!(shop.text(), extracted);
    shop.ui.press("ctrl-z");
    assert_eq!(shop.text(), VENDA);

    // Encapsulate a field used in a closed file, leaving one of the uses out.
    shop.select("total");
    shop.ui.press("ctrl-r ctrl-e");
    shop.wait_preview(&["Caixa.cs", "Venda.cs"]);
    shop.ui.click("Alteração: Linha 6 de Caixa.cs");
    shop.ui.shot("423-encapsular-campo");
    shop.ui.click("Aplicar Linha 9 de Venda.cs");
    shop.ui.click("Aplicar");
    shop.ui.wait_until("o código mudar", |ui| {
        ui.with(|_, cx| panel.read(cx).text(cx).contains("public decimal Total {"))
    });
    assert!(shop.text().contains("var bruto = total * 2;"));
    assert_eq!(shop.disk("Caixa.cs"), CAIXA.replace("venda.total", "venda.Total"));
    shop.ui.press("ctrl-z");
    assert_eq!(shop.text(), VENDA);
    fs::write(shop.folder.join("Caixa.cs"), CAIXA).unwrap();

    // The interface goes to a file of its own.
    shop.select("Venda");
    shop.select("class Venda");
    shop.ui.press("ctrl-r ctrl-i");
    shop.wait_preview(&["IVenda.cs", "Venda.cs"]);
    shop.ui.shot("422-previa-extrair-interface");
    shop.ui.click("Aplicar");
    let interface = shop.folder.join("IVenda.cs");
    shop.ui.wait_until("a interface ser criada", |ui| interface.exists() && ui.shows("IVenda.cs"));
    shop.ui.settle();
    assert!(shop.disk("IVenda.cs").starts_with("namespace Loja;\n\npublic interface IVenda\n{"));
    assert_eq!(shop.text(), VENDA.replace("class Venda", "class Venda : IVenda"));

    // The second type of the file, too.
    shop.select("class Cupom");
    assert!(shop.offered().contains(&Refactoring::MoveType));
    shop.ui.act(Refactor(Refactoring::MoveType));
    shop.wait_preview(&["Cupom.cs", "Venda.cs"]);
    shop.ui.press("enter");
    shop.ui.wait_until("o tipo mudar de arquivo", |ui| ui.shows("Cupom.cs"));
    shop.ui.settle();
    assert!(!shop.text().contains("Cupom") && shop.disk("Cupom.cs").contains("class Cupom"));

    // A name for a number, without a preview because it stays in the file.
    shop.select("1.5m");
    shop.ui.act(Refactor(Refactoring::IntroduceConstant));
    shop.ui.wait_until("a constante abrir para renomear", |ui| ui.shows("Renomear V"));
    shop.ui.press("escape");
    assert!(shop.text().contains("const decimal V = 1.5m;"), "{}", shop.text());
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn the_namespace_follows_the_folder() {
    let mut shop = Shop::open();
    shop.ui.click("Modelos");
    shop.ui.wait_until("a pasta abrir", |ui| ui.shows("Nota.cs"));
    shop.ui.double_click("Nota.cs");
    // The server wants the cursor there, and not a selection.
    let at = "namespace Lo".len();
    shop.select_range(at..at);
    assert!(shop.offered().contains(&Refactoring::SyncNamespace), "{:?}", shop.offered());
    shop.ui.act(Refactor(Refactoring::SyncNamespace));
    let panel = shop.panel();
    shop.ui.wait_until("o namespace mudar", |ui| {
        ui.with(|_, cx| panel.read(cx).text(cx).starts_with("namespace Loja.Modelos;"))
    });
}

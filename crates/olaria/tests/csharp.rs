//! C# support with the Roslyn server and the real SDK.
//!
//! The first time, it downloads the server: `cargo test -p olaria --test csharp -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf, process::Command};

use common::Ui;
use gpui_kit::{
    component::{dock::DockPlacement, input},
    px,
    test::TestWindowExt as _,
};
use olaria::integrations::language::LanguageStatus;
use olaria_core::dotnet::Dotnet;

const PEDIDO: &str = "namespace Loja;\n\n/// <summary>Um pedido.</summary>\npublic class Pedido\n{\n    \
                      public decimal Total() => 1m;\n}\n";

fn open_shop() -> (Ui, PathBuf) {
    open_shop_with(&[])
}

/// Like [`open_shop`], with more files in the project before the server loads it.
fn open_shop_with(files: &[(&str, &str)]) -> (Ui, PathBuf) {
    let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
    let folder = ui.home.join("Loja");
    let created = Command::new("dotnet")
        .args(["new", "console", "-n", "Loja", "-o"])
        .arg(&folder)
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    fs::write(folder.join("Pedido.cs"), PEDIDO).unwrap();
    fs::write(folder.join("Program.cs"), "using Loja;\n\nvar pedido = new Pedido();\n").unwrap();
    for (name, text) in files {
        fs::write(folder.join(name), text).unwrap();
    }

    let workspace = ui.workspace.clone();
    let project = folder.join("Loja.csproj");
    ui.with(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_solution(project, window, cx));
    });
    ui.settle();
    ui.double_click("Program.cs");
    ui.wait_ready();
    (ui, folder)
}

impl Ui {
    fn wait_ready(&mut self) {
        self.wait_seconds(240, "o servidor de C# ficar pronto", |ui| {
            let workspace = ui.workspace.clone();
            ui.with(|_, cx| match workspace.read(cx).language_status(cx) {
                Some(LanguageStatus::Failed(message)) => panic!("{message}"),
                status => status == Some(LanguageStatus::Ready),
            })
        });
    }

    /// Opens the quick actions at a point in the file and returns their titles.
    fn open_quick_actions(&mut self, file: &std::path::Path, position: (u32, u32)) -> Vec<String> {
        let workspace = self.workspace.clone();
        let editor = self.with(|window, cx| {
            let view = workspace.read(cx).editor().unwrap().clone();
            let panel = view.read(cx).find(file, cx).unwrap();
            view.update(cx, |view, cx| view.activate(&panel, window, cx));
            panel.update(cx, |panel, cx| panel.go_to(position, window, cx));
            panel.read(cx).editor().clone()
        });
        self.settle();
        for _ in 0..20 {
            self.with(|window, cx| window.dispatch_action(Box::new(input::ToggleCodeActions), cx));
            for _ in 0..4 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                self.settle();
            }
            let titles: Vec<_> = self.with(|_, cx| {
                let menu = editor.read(cx).code_action_menu_state();
                let items = menu.items.iter().filter(|_| menu.open);
                items.map(|item| item.action.title.clone()).collect()
            });
            if !titles.is_empty() {
                return titles;
            }
        }
        Vec::new()
    }

    fn text_of(&mut self, file: &std::path::Path) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.find(file, cx).unwrap().read(cx).text(cx).to_string()
        })
    }

    fn restore(&mut self, file: &std::path::Path, text: &str) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let panel = workspace.read(cx).editor().unwrap().read(cx).find(file, cx).unwrap();
            panel.update(cx, |panel, cx| panel.restore_unsaved(text.into(), window, cx));
        });
        self.settle();
    }

    fn text_and_cursor(&mut self) -> (String, (u32, u32)) {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().read(cx);
            (active.text(cx).to_string(), active.cursor(cx))
        })
    }

    fn has_completions(&mut self) -> bool {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().read(cx);
            active.editor().read(cx).completion_menu_state().open
        })
    }
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn completes_diagnoses_navigates_and_renames() {
    let (mut ui, folder) = open_shop();

    ui.press("ctrl-end");
    ui.type_text("pedido.To");
    ui.wait_until("as sugestões abrirem", Ui::has_completions);
    ui.settle();
    ui.shot("20-sugestoes");
    ui.press("enter");
    let (text, _) = ui.text_and_cursor();
    assert!(text.ends_with("pedido.Total"), "{text}");

    ui.wait_until("o erro de sintaxe aparecer", |ui| ui.errors().contains(&"CS1002".to_owned()));
    ui.with(|window, cx| window.dispatch_action(Box::new(olaria::actions::ShowProblems), cx));
    ui.settle();
    ui.shot("21-erros");
    ui.type_text("();");
    ui.wait_until("o erro sumir", |ui| ui.errors().is_empty());

    // Definition: from the usage in Program.cs to the declaration in Pedido.cs.
    ui.with(|window, cx| window.dispatch_action(Box::new(input::GoToDefinition), cx));
    ui.press("left");
    ui.press("left");
    ui.press("left");
    ui.with(|window, cx| window.dispatch_action(Box::new(input::GoToDefinition), cx));
    ui.wait_until("abrir a definição", |ui| ui.text_and_cursor().0 == PEDIDO);
    assert_eq!(ui.text_and_cursor().1, (6, 20));

    // Rename: changes both open files.
    ui.press("f2");
    ui.shot("22-renomear");
    ui.with(|window, cx| window.input("Soma", cx));
    ui.press("enter");
    ui.wait_until("renomear", |ui| ui.text_and_cursor().0.contains("decimal Soma()"));
    ui.press("ctrl-shift-s");
    ui.wait_until("salvar os dois", |_| {
        fs::read_to_string(folder.join("Program.cs")).unwrap().contains("pedido.Soma();")
    });

    ui.press("shift-f12");
    ui.wait_until("listar as referências", |ui| {
        ui.shows("Linha 3: pedido.Soma();") || ui.shows("Linha 4: pedido.Soma();")
    });
    ui.shot("23-referencias");
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn quick_action_changes_the_code() {
    let (mut ui, _) = open_shop();
    // On the `var`, the server offers to replace it with the type.
    ui.press("ctrl-end");
    ui.press("up");
    ui.press("home");
    ui.press("right");
    let workspace = ui.workspace.clone();
    ui.wait_until("as ações aparecerem", |ui| {
        ui.with(|window, cx| window.dispatch_action(Box::new(input::ToggleCodeActions), cx));
        ui.settle();
        ui.with(|_, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().read(cx);
            active.editor().read(cx).code_action_menu_state().open
        })
    });
    ui.shot("24-acoes-rapidas");
    let (before, _) = ui.text_and_cursor();
    ui.press("enter");
    ui.wait_until("a ação mudar o código", |ui| ui.text_and_cursor().0 != before);
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn every_offered_quick_action_changes_the_code() {
    let (mut ui, folder) = open_shop();
    let code = "namespace Loja;\n\npublic class Cliente\n{\n    public string Nome = \"\";\n    \
                public int Soma(int a)\n    {\n        var dobro = a * 2;\n        if (dobro > 1) \
                return dobro;\n        return Outro(a);\n    }\n}\n\npublic class Vizinho { }\n";
    fs::write(folder.join("Cliente.cs"), code).unwrap();
    let file = folder.join("Cliente.cs");
    let workspace = ui.workspace.clone();
    ui.with(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_solution(folder.join("Loja.csproj"), window, cx)
        });
    });
    ui.settle();
    ui.double_click("Cliente.cs");
    ui.wait_ready();
    let mut tried = Vec::new();
    // Class, field, method, variable, condition, nonexistent name and the second class.
    for (line, column) in [(2, 15), (4, 19), (5, 16), (7, 10), (8, 9), (9, 17), (13, 15)] {
        for index in 0..40 {
            let titles = ui.open_quick_actions(&file, (line, column));
            let Some(title) = titles.get(index) else { break };
            tried.push(title.clone());
            for _ in 0..index {
                ui.press("down");
            }
            ui.press("enter");
            ui.wait_until(title, |ui| {
                // What goes beyond the file stops in the preview.
                if ui.shows("Aplicar") {
                    ui.click("Aplicar");
                }
                ui.text_of(&file) != code
            });
            ui.restore(&file, code);
        }
    }
    // Titles come in the SDK's language.
    let is_fix_all =
        |title: &String| title.starts_with("Corrigir Tudo") || title.starts_with("Fix All");
    assert!(tried.iter().any(is_fix_all), "{tried:?}");
    let moved = fs::read_to_string(folder.join("Vizinho.cs")).unwrap();
    assert!(moved.contains("public class Vizinho"), "{moved}");
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn renaming_the_file_renames_the_type_and_its_references() {
    let (mut ui, folder) = open_shop();
    ui.click("Pedido.cs");
    ui.press("f2");
    ui.type_text("Encomenda");
    ui.press("enter");
    ui.wait_until("perguntar sobre o tipo", |ui| ui.shows("Sim"));
    ui.shot("96-renomear-tipo");
    ui.click("Sim");
    let workspace = ui.workspace.clone();
    let text_of = move |ui: &mut Ui, path: PathBuf| {
        let workspace = workspace.clone();
        ui.with(move |_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            match editor.find(&path, cx) {
                Some(panel) => panel.read(cx).text(cx).to_string(),
                None => fs::read_to_string(&path).unwrap_or_default(),
            }
        })
    };
    let (program, renamed) = (folder.join("Program.cs"), folder.join("Encomenda.cs"));
    ui.wait_until("trocar a referência", |ui| {
        text_of(ui, program.clone()).contains("new Encomenda()")
    });
    assert!(renamed.is_file());
    assert!(!folder.join("Pedido.cs").exists());
    assert!(text_of(&mut ui, renamed).contains("class Encomenda"));
    ui.shot("97-tipo-renomeado");
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn references_tell_reads_from_writes() {
    let (mut ui, folder) = open_shop();
    let order = folder.join("Pedido.cs");
    ui.double_click("Pedido.cs");
    let text = "namespace Loja;\n\npublic class Pedido\n{\n    private decimal total;\n\n    \
                public void Somar(decimal item)\n    {\n        total = total + item;\n    }\n}\n";
    ui.restore(&order, text);
    let workspace = ui.workspace.clone();
    // On the declaration: three places, of which the assignment is a write.
    ui.with(|window, cx| {
        let panel = workspace.read(cx).editor().unwrap().read(cx).find(&order, cx).unwrap();
        panel.update(cx, |panel, cx| panel.go_to((4, 22), window, cx));
    });
    ui.wait_until("o Roslyn realçar as referências", |ui| {
        let workspace = ui.workspace.clone();
        ui.with(|_, cx| {
            let panel = workspace.read(cx).editor().unwrap().read(cx).find(&order, cx).unwrap();
            let references = panel.read(cx).references().to_vec();
            references.len() == 3
                && references.iter().any(|r| r.write)
                && references.iter().any(|r| !r.write)
        })
    });
    ui.shot("286-referencias-escrita");
}

/// Edit › Advanced reaches the language server: commenting out a broken line clears the error.
#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn commenting_a_broken_line_clears_its_error() {
    let (mut ui, _) = open_shop();
    // Compiler errors; with the line commented, only a style suggestion (IDE0059) remains.
    let has_error = |ui: &mut Ui| ui.errors().iter().any(|code| code.starts_with("CS"));
    ui.press("ctrl-end");
    ui.type_text("pedido.Nada()");
    ui.wait_until("o erro aparecer", has_error);
    ui.press("ctrl-k ctrl-c");
    assert!(ui.text_and_cursor().0.ends_with("// pedido.Nada()"));
    ui.wait_until("o erro sumir", |ui| !has_error(ui));
    ui.press("ctrl-z");
    ui.wait_until("o erro voltar", has_error);
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn go_to_all_lists_types_and_members() {
    let servico = "namespace Loja.Servicos;\n\npublic class PedidoServico\n{\n    \
                   public decimal ProcessarSaldo() => 0m;\n    public int Parcelas { get; set; }\n}\n";
    let (mut ui, _) = open_shop_with(&[("PedidoServico.cs", servico)]);
    ui.double_click("PedidoServico.cs");
    ui.wait_ready();

    ui.press("ctrl-t");
    ui.with(|window, cx| window.input("t:PS", cx));
    ui.wait_until("o tipo PedidoServico aparecer", |ui| ui.shows("PedidoServico"));
    ui.shot("241-ir-para-tipo");
    ui.press("escape");

    ui.press("ctrl-t");
    ui.with(|window, cx| window.input("m:proc", cx));
    ui.wait_until("o método aparecer", |ui| ui.shows("ProcessarSaldo"));
    ui.press("enter");
    ui.wait_until("o arquivo do método abrir", |ui| {
        let workspace = ui.workspace.clone();
        ui.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).cursor(cx).0 == 5
        })
    });

    // "Documento atual" lists the file's own symbols, with nothing typed.
    ui.press("ctrl-t");
    ui.click("Somente o documento atual");
    ui.wait_until("as propriedades do arquivo aparecerem", |ui| ui.shows("Parcelas : int"));
    ui.shot("244-documento-atual");
}

const DESCONTO: &str = r#"namespace Loja;

/// <summary>Uma promoção da loja.</summary>
public class Desconto
{
    private decimal limite = 100;

    /// <summary>Aplica uma taxa de desconto a um valor.</summary>
    /// <param name="valor">O valor sem desconto.</param>
    /// <param name="taxa">A taxa, de 0 a 1.</param>
    /// <returns>O valor com desconto.</returns>
    public decimal Aplicar(decimal valor, decimal taxa) => valor > limite ? valor - valor * taxa : valor;

    /// <inheritdoc cref="Aplicar(decimal, decimal)"/>
    public decimal Aplicar(decimal valor) => Aplicar(valor, 0.1m);

    [Obsolete("Use Aplicar")]
    public decimal Antigo(decimal valor) => valor;

    public void Mostrar()
    {
        var total = Aplicar(250, 0.2m);
        var antigo = Antigo(10);
        Console.WriteLine($"{total} e {antigo}\n");
    }
}
"#;

impl Ui {
    fn code_panel(&mut self) -> gpui_kit::Entity<olaria::views::editor::DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    /// Puts the cursor right after the first `text`.
    fn go_after(&mut self, text: &str) {
        let panel = self.code_panel();
        self.with(|window, cx| {
            let source = panel.read(cx).text(cx);
            let before = &source[..source.find(text).unwrap() + text.len()];
            let line = before.matches('\n').count() as u32;
            let column = before.rsplit('\n').next().unwrap().chars().count() as u32;
            panel.update(cx, |panel, cx| panel.go_to((line, column), window, cx));
        });
        self.settle();
    }

    /// Room that a hint takes just before `text`, in pixels.
    fn hint_width(&mut self, text: &str) -> f32 {
        let panel = self.code_panel();
        self.with(|_, cx| {
            let editor = panel.read(cx).editor().read(cx);
            let at = editor.value().find(text).unwrap();
            let x = |offset: usize| {
                f32::from(editor.range_to_bounds(&(offset..offset + 1)).unwrap().left())
            };
            // Without a hint, all letters are as wide as the next one.
            (x(at + 1) - x(at - 1)) - 2. * (x(at + 2) - x(at + 1))
        })
    }

    fn set_language_option(&mut self, option: olaria::actions::LanguageOption) {
        self.act(olaria::actions::SetLanguageOption(option));
    }

    fn colored_texts(&mut self) -> Vec<String> {
        let panel = self.code_panel();
        self.with(|_, cx| {
            let panel = panel.read(cx);
            let text = panel.text(cx);
            panel.semantic_ranges(cx).into_iter().map(|range| text[range].to_owned()).collect()
        })
    }
}

/// Quick info, parameter info, inlay hints and semantic colors (OLARIA-041).
#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn code_explains_itself() {
    use olaria::actions::LanguageOption;
    use olaria_core::language::options::{HintDisplay, HintKind};

    let (mut ui, folder) = open_shop_with(&[("Desconto.cs", DESCONTO)]);
    ui.double_click("Desconto.cs");
    let file = folder.join("Desconto.cs");

    // Colors, once the server has checked the file.
    ui.wait_until("as cores semânticas chegarem", |ui| {
        let texts = ui.colored_texts();
        ["Desconto", "Aplicar", "limite", "taxa", "total", "Antigo"]
            .iter()
            .all(|name| texts.iter().any(|text| text == name))
    });
    ui.act(olaria::actions::UseLightTheme);
    ui.shot("403-cores-semanticas-claro");
    ui.act(olaria::actions::UseDarkTheme);
    ui.shot("404-cores-semanticas-escuro");
    ui.set_language_option(LanguageOption::SemanticColors);
    ui.wait_until("as cores saírem", |ui| ui.colored_texts().is_empty());
    ui.set_language_option(LanguageOption::SemanticColors);
    ui.wait_until("as cores voltarem", |ui| !ui.colored_texts().is_empty());

    // Hints: literals by default, the type of `var` after ticking its box.
    ui.wait_until("a dica do literal aparecer", |ui| ui.hint_width("250, 0.2m") > 20.);
    assert!(ui.hint_width("total = Aplicar").abs() < 1.);
    ui.set_language_option(LanguageOption::Hint(HintKind::VariableTypes));
    ui.wait_until("a dica do tipo aparecer", |ui| ui.hint_width("total = Aplicar") > 20.);
    ui.go_after("void Mostrar()\n    {");
    ui.shot("402-dicas-embutidas");
    // The cursor goes over the hint in one step, and copying leaves it out.
    ui.go_after("var total = Aplicar");
    ui.press("right");
    ui.press("right");
    let (_, cursor) = ui.text_and_cursor();
    assert_eq!(cursor.1, "        var total = Aplicar(2".len() as u32 + 1);
    ui.press("home");
    ui.press("shift-end");
    ui.press("ctrl-c");
    let copied = ui.with(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
    assert_eq!(copied.trim(), "var total = Aplicar(250, 0.2m);");

    ui.set_language_option(LanguageOption::Hints(HintDisplay::WhilePressed));
    ui.wait_until("as dicas saírem", |ui| ui.hint_width("250, 0.2m") < 1.);
    ui.hold_alt_f1(true);
    ui.wait_until("as dicas aparecerem com a tecla", |ui| ui.hint_width("250, 0.2m") > 20.);
    ui.hold_alt_f1(false);
    ui.wait_until("as dicas saírem ao soltar", |ui| ui.hint_width("250, 0.2m") < 1.);

    // Quick info from the keyboard.
    ui.go_after("var total = Apl");
    ui.press("ctrl-k ctrl-i");
    let panel = ui.code_panel();
    ui.wait_until("as informações rápidas abrirem", |ui| {
        ui.with(|_, cx| {
            let editor = panel.read(cx).editor().read(cx);
            editor.hover_popover().is_some_and(|popover| {
                let text = format!("{:?}", popover.hover.contents);
                text.contains("decimal Desconto.Aplicar")
                    && text.contains("Aplica uma taxa de desconto")
                    && text.contains("O valor com desconto")
            })
        })
    });
    ui.shot("400-informacoes-rapidas");
    ui.press("escape");

    // Parameter info while typing a call.
    ui.go_after("{antigo}\\n\");");
    ui.press("enter");
    ui.type_text("Aplicar(");
    let active = |ui: &mut Ui| {
        let panel = ui.code_panel();
        ui.with(|_, cx| {
            let help = panel.read(cx).signature_help()?;
            let signature = help.current();
            Some((help.signatures.len(), signature.label[signature.active.clone()?].to_owned()))
        })
    };
    ui.wait_until("a ajuda abrir", |ui| active(ui) == Some((2, "decimal valor".into())));
    ui.type_text("250, ");
    ui.wait_until("a vírgula avançar", |ui| active(ui) == Some((2, "decimal taxa".into())));
    ui.settle();
    ui.shot("401-informacoes-de-parametro");
    ui.press("escape");
    ui.press("escape");
    assert_eq!(active(&mut ui), None);

    // An error links to its page, only in the editor.
    ui.restore(&file, &DESCONTO.replace("Antigo(10)", "Sumiu(10)"));
    ui.wait_until("o erro aparecer", |ui| ui.errors().contains(&"CS0103".to_owned()));
    let linked = ui.with(|_, cx| {
        let editor = panel.read(cx).editor().read(cx);
        let mut messages = editor.diagnostics().unwrap().iter().map(|item| item.message.clone());
        messages.any(|message| message.starts_with("[CS0103](https://learn.microsoft.com/"))
    });
    assert!(linked);
}

impl Ui {
    fn hold_alt_f1(&mut self, down: bool) {
        use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput};
        let keystroke = Keystroke::parse("alt-f1").unwrap();
        let event = match down {
            true => PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            }),
            false => PlatformInput::KeyUp(KeyUpEvent { keystroke }),
        };
        self.with(|window, cx| window.dispatch_event(event, cx));
        self.settle();
    }
}

const FORMAS: &str = r#"namespace Loja;

public interface IForma
{
    decimal Area();
}

public interface IUnica
{
    void Fazer();
}

public abstract class Forma : IForma
{
    public abstract decimal Area();

    public virtual string Nome(int x) => "forma";
}

public partial class Quadrado : Forma, IUnica
{
    public override decimal Area() => 4;

    public override string Nome(int outro) => base.Nome(outro);

    public void Fazer() { }
}
"#;

const CIRCULO: &str = r#"namespace Loja;

public class Circulo : IForma
{
    public decimal Area() => 3;
}

public partial class Quadrado
{
    public int Lados => 4;
}
"#;

const DESENHO: &str = r#"namespace Loja;

public static class Desenho
{
    public static decimal Medir(IForma forma)
    {
        return forma.Area();
    }

    public static void Pintar(IUnica unica)
    {
        var quadrado = new Quadrado();
        var area = Medir(quadrado);
        unica.Fazer();
        Console.WriteLine(area);
    }

    public static void Comecar()
    {
        Pintar(new Quadrado());
    }

    public static void Abrir()
    {
        Comecar();
        Comecar();
    }
}
"#;

impl Ui {
    /// Uses the open tab of this file. The lists below may show its name too.
    fn bring(&mut self, name: &str) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            let panel =
                editor.read(cx).documents().find(|it| it.read(cx).name() == name).unwrap().clone();
            editor.update(cx, |editor, cx| editor.activate(&panel, window, cx));
        });
        self.settle();
    }

    /// The tab in use and the line of its cursor, starting at 1.
    fn place(&mut self) -> (String, u32) {
        let panel = self.code_panel();
        self.with(|_, cx| (panel.read(cx).name().to_string(), panel.read(cx).cursor(cx).0))
    }

    fn peeked(&mut self) -> Option<(String, u32)> {
        let panel = self.code_panel();
        self.with(|_, cx| {
            let code = panel.read(cx).peek()?.read(cx).panel()?.read(cx);
            Some((code.name().to_string(), code.cursor(cx).0))
        })
    }

    /// What the "Localizar" window says it found.
    fn found(&mut self) -> Option<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.find_panel().read(cx).message().map(|status| status.to_string())
        })
    }

    fn hierarchy(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.hierarchy().read(cx).rows().into_iter().map(|row| row.label).collect()
        })
    }
}

/// Peek, implementations, base members and hierarchies (OLARIA-042).
#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn goes_through_definitions_and_hierarchies() {
    let files = [("Formas.cs", FORMAS), ("Circulo.cs", CIRCULO), ("Desenho.cs", DESENHO)];
    let (mut ui, folder) = open_shop_with(&files);
    ui.double_click("Desenho.cs");

    // Peek a method of another file, and edit it there.
    ui.go_after("return forma.Ar");
    ui.press("alt-f12");
    ui.wait_until("a espiada abrir", |ui| ui.peeked() == Some(("Formas.cs".into(), 5)));
    assert_eq!(ui.place(), ("Desenho.cs".into(), 7));
    ui.shot("410-espiar-definicao");
    ui.press("end");
    ui.type_text(" // aqui");
    let edited = FORMAS.replacen("Area();", "Area(); // aqui", 1);
    assert_eq!(ui.text_of(&folder.join("Formas.cs")), edited);
    // A peek from inside the peek.
    ui.press("escape");
    assert_eq!(ui.peeked(), None);

    // A partial class has a definition in each file.
    ui.go_after("var quadrado = new Quad");
    ui.press("alt-f12");
    ui.wait_until("as definições aparecerem", |ui| {
        ui.shows("Circulo.cs, linha 8: public partial class Quadrado")
    });
    ui.press("down");
    ui.shot("411-espiar-varias");
    ui.press("escape");
    assert_eq!(ui.peeked(), None);
    assert_eq!(ui.place(), ("Desenho.cs".into(), 12));

    // One implementation opens; several are listed.
    ui.go_after("unica.Faz");
    ui.press("ctrl-f12");
    ui.wait_until("a implementação abrir", |ui| ui.place() == ("Formas.cs".into(), 26));
    ui.press("alt-left");
    ui.wait_until("voltar", |ui| ui.place() == ("Desenho.cs".into(), 14));
    ui.go_after("return forma.Ar");
    ui.press("ctrl-f12");
    ui.wait_until("as implementações aparecerem", |ui| {
        ui.found().is_some_and(|status| status.starts_with("Implementações de Area: 2"))
    });
    ui.shot("412-implementacoes");

    // From an override to the base member, and from there to the interface's.
    ui.bring("Formas.cs");
    ui.go_after("public override string No");
    ui.press("alt-home");
    ui.wait_until("o membro base abrir", |ui| ui.place() == ("Formas.cs".into(), 17));
    ui.go_after("public abstract decimal Ar");
    ui.press("alt-home");
    ui.wait_until("o membro da interface abrir", |ui| ui.place() == ("Formas.cs".into(), 5));

    // Calls, three levels up.
    let workspace = ui.workspace.clone();
    ui.with(|window, cx| {
        workspace.read(cx).editor().unwrap().clone().update(cx, |editor, cx| {
            editor.resize_dock(DockPlacement::Bottom, px(330.), window, cx);
        });
    });
    ui.bring("Desenho.cs");
    ui.go_after("public static decimal Med");
    ui.press("ctrl-k ctrl-t");
    ui.wait_until("quem chama aparecer", |ui| {
        ui.hierarchy().contains(&"Loja.Desenho.Pintar(Loja.IUnica)".into())
    });
    for (name, caller) in
        [("Pintar(Loja.IUnica)", "Loja.Desenho.Comecar()"), ("Comecar()", "Loja.Desenho.Abrir()")]
    {
        let short = name.split('(').next().unwrap();
        ui.click(&format!("Expandir Loja.Desenho.{name}"));
        assert!(!ui.hierarchy().contains(&caller.into()));
        ui.click(&format!("Expandir Chamadas para \"{short}\""));
        ui.wait_until("o nível seguinte aparecer", |ui| ui.hierarchy().contains(&caller.into()));
    }
    ui.click("Hierarquia: Loja.Desenho.Abrir()");
    assert!(ui.shows("Desenho.cs, linha 25: Comecar();"));
    ui.shot("413-hierarquia-de-chamadas");
    ui.double_click("Desenho.cs, linha 25: Comecar();");
    assert_eq!(ui.place(), ("Desenho.cs".into(), 25));

    // Types.
    ui.go_after("var quadrado = new Quad");
    ui.act(olaria::actions::ShowTypeHierarchy);
    ui.wait_until("os tipos base aparecerem", |ui| ui.hierarchy().contains(&"Loja.Forma".into()));
    ui.click("Expandir Loja.Forma");
    ui.wait_until("a interface aparecer", |ui| ui.hierarchy().contains(&"Loja.IForma".into()));
    ui.click("Expandir Tipos derivados");
    ui.settle();
    ui.shot("414-hierarquia-de-tipos");
}

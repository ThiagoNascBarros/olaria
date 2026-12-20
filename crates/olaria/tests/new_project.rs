//! "Criar um novo projeto" with the templates of the installed SDK.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::fs;

use common::Ui;
use olaria_core::dotnet::Dotnet;

fn real_sdk() -> Ui {
    Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()))
}

impl Ui {
    fn open_templates(&mut self) {
        self.click("Criar um projeto");
        self.wait_until("os modelos aparecerem", |ui| ui.shows("Aplicativo do Console C#"));
    }

    fn search_templates(&mut self, text: &str) {
        self.click("Pesquisar modelos");
        self.type_text(text);
        self.settle();
    }

    fn choose(&mut self, menu: &str, item: &str) {
        self.click(menu);
        self.click(item);
    }
}

#[test]
fn creates_a_web_api_with_its_options() {
    let mut ui = real_sdk();
    ui.open_templates();
    ui.shot("130-novo-projeto-lista");

    ui.choose("Linguagem", "C#");
    ui.choose("Plataforma", "Linux");
    ui.choose("Tipo de projeto", "Web");
    ui.search_templates("api");
    ui.shot("131-novo-projeto-filtro");
    assert!(ui.shows("API Web do ASP.NET Core C#"));
    assert!(!ui.shows("Aplicativo do Console C#"));
    assert!(!ui.shows("Biblioteca de Classes C#"));

    ui.click("API Web do ASP.NET Core C#");
    ui.click("Próximo");
    ui.fill("name", "Loja.Api");
    ui.fill("solution", "Loja");
    ui.wait_until("a prévia listar os arquivos", |ui| ui.shows("appsettings.json"));
    ui.shot("132-configurar");

    ui.click("Próximo");
    for label in ["Estrutura", "Tipo de autenticação", "Configurar para HTTPS", "Usar controles"]
    {
        assert!(ui.shows(label), "{label}");
    }
    assert!(ui.shows("Habilitar o suporte a OpenAPI"));
    ui.click("Usar controles");
    ui.shot("133-informacoes-adicionais");

    ui.click("Criar");
    let project = ui.home.join("projetos/Loja/Loja.Api");
    ui.wait_until("o projeto abrir", |ui| ui.shows("Program.cs"));
    assert!(project.join("Loja.Api.csproj").is_file());
    assert!(project.join("Controllers").is_dir(), "a caixa Usar controles foi respeitada");
    ui.shot("134-webapi-criado");
    // Nothing is left of the temporary folder.
    let names: Vec<String> = fs::read_dir(ui.home.join("projetos"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["Loja"]);
}

#[test]
fn filters_combine_and_clear_all_brings_everything_back() {
    let mut ui = real_sdk();
    ui.open_templates();
    ui.choose("Linguagem", "F#");
    assert!(ui.shows("Aplicativo do Console F#"));
    assert!(!ui.shows("Aplicativo do Console C#"));
    ui.search_templates("nada-assim");
    assert!(ui.shows("Nenhum modelo corresponde aos critérios de pesquisa."));
    ui.click("Limpar tudo");
    assert!(ui.shows("Aplicativo do Console C#"));
    assert!(ui.shows("Aplicativo do Console F#"));
}

#[test]
fn creates_a_class_library_and_remembers_it_as_recent() {
    let mut ui = real_sdk();
    ui.open_templates();
    ui.search_templates("biblioteca de classes");
    ui.click("Biblioteca de Classes C#");
    ui.click("Próximo");
    ui.fill("name", "Loja.Dominio");
    ui.click("Próximo");
    ui.click("Criar");
    ui.wait_until("o projeto abrir", |ui| ui.shows("Class1.cs"));
    assert!(ui.home.join("projetos/Loja.Dominio/Loja.Dominio/Loja.Dominio.csproj").is_file());

    // The recent list survives: it is on disk, and a new screen reads it.
    ui.act(olaria::actions::NewProject);
    ui.wait_until("os modelos aparecerem", |ui| ui.shows("Aplicativo do Console C#"));
    assert!(ui.shows("Fixar Biblioteca de Classes C#"));
    ui.click("Fixar Biblioteca de Classes C#");
    assert!(ui.shows("Desafixar Biblioteca de Classes C#"));
    ui.click("Remover Biblioteca de Classes C# da lista");
    assert!(!ui.shows("Desafixar Biblioteca de Classes C#"));
}

#[test]
fn keyboard_moves_like_visual_studio() {
    let mut ui = real_sdk();
    ui.open_templates();
    ui.press("alt-s");
    ui.type_text("xunit");
    ui.settle();
    ui.press("down");
    ui.press("enter");
    assert!(ui.shows("Nome do projeto"), "Enter vai para o próximo passo");
    ui.press("escape");
    assert!(ui.shows("Pesquisar modelos"), "Esc volta um passo");
    ui.press("escape");
    ui.press("escape");
    assert!(!ui.shows("Pesquisar modelos"), "no primeiro passo, Esc fecha");
}

#[test]
fn adds_an_xunit_project_to_the_open_solution() {
    let mut ui = real_sdk();
    ui.open_templates();
    ui.click("Próximo");
    ui.fill("name", "Loja");
    ui.click("Próximo");
    ui.click("Criar");
    ui.wait_until("a solução abrir", |ui| ui.shows("Program.cs"));

    ui.right_click("Solução Loja");
    ui.click("Adicionar");
    ui.click("Novo projeto...");
    ui.wait_until("os modelos aparecerem", |ui| ui.shows("Aplicativo do Console C#"));
    ui.search_templates("xunit");
    ui.click("Projeto de Teste xUnit C#");
    ui.click("Próximo");
    ui.fill("name", "Loja.Testes");
    ui.click("Próximo");
    ui.shot("135-adicionar-xunit");
    ui.click("Adicionar");
    ui.wait_until("o projeto entrar na solução", |ui| ui.shows("Loja.Testes"));
    let root = ui.home.join("projetos/Loja");
    assert!(root.join("Loja.Testes/Loja.Testes.csproj").is_file());
    let solution = fs::read_to_string(root.join("Loja.slnx")).unwrap();
    assert!(solution.contains("Loja.Testes.csproj"), "{solution}");
}

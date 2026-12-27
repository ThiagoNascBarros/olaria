//! "Publicar" with publish profiles (OLARIA-065).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::Path};

use common::Ui;
use olaria::{
    actions::PublishProject,
    views::editor::{PublishPanel, PublishState},
};

impl Ui {
    fn publish_page<R>(&mut self, project: &Path, read: impl FnOnce(&PublishPanel) -> R) -> R {
        let project = project.to_path_buf();
        self.read_editor(move |editor, cx| {
            read(editor.publish_page(&project, cx).unwrap().read(cx))
        })
    }
}

#[test]
fn creates_edits_and_renames_profiles_in_place() {
    let mut ui = Ui::new();
    let folder = ui.home.join("Loja");
    fs::create_dir_all(&folder).unwrap();
    let project = folder.join("Loja.csproj");
    let text = "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0\
                </TargetFramework></PropertyGroup></Project>";
    fs::write(&project, text).unwrap();
    fs::write(folder.join("Program.cs"), "Console.WriteLine(1);\n").unwrap();
    ui.open_solution(project.clone());

    ui.right_click("Loja");
    assert!(ui.shows("Publicar..."));
    ui.click("Publicar...");
    ui.settle();
    assert!(ui.shows("Adicionar perfil de publicação (Pasta)"));
    ui.shot("610-publicar-sem-perfil");

    ui.click("Adicionar perfil de publicação (Pasta)");
    ui.wait_until("o perfil aparecer", |ui| {
        ui.publish_page(&project, |page| page.profile().is_some())
    });
    let pubxml = folder.join("Properties/PublishProfiles/FolderProfile.pubxml");
    assert!(pubxml.exists());

    ui.click("Runtime de destino");
    ui.click("linux-x64");
    ui.wait_until("o runtime ser gravado", |ui| {
        ui.publish_page(&project, |page| page.profile().unwrap().runtime == "linux-x64")
    });
    ui.click("Modo de implantação");
    ui.click("Autocontido");
    ui.click("Produzir um único arquivo");
    ui.wait_until("as opções serem gravadas", |ui| {
        ui.publish_page(&project, |page| {
            let profile = page.profile().unwrap();
            profile.self_contained && profile.single_file
        })
    });
    let saved = fs::read_to_string(&pubxml).unwrap();
    assert!(saved.contains("<RuntimeIdentifier>linux-x64</RuntimeIdentifier>"), "{saved}");
    assert!(saved.contains("<PublishSingleFile>true</PublishSingleFile>"), "{saved}");
    assert!(saved.contains("<SelfContained>true</SelfContained>"), "{saved}");
    ui.shot("611-perfil-de-pasta");

    // The name is typed in place, without a dialog.
    ui.click("Renomear");
    ui.press("ctrl-a");
    ui.type_text("Produção");
    ui.press("enter");
    ui.wait_until("o perfil ser renomeado", |ui| {
        ui.publish_page(&project, |page| page.profile().is_some_and(|it| it.name == "Produção"))
    });
    assert!(folder.join("Properties/PublishProfiles/Produção.pubxml").exists());
    assert!(!pubxml.exists());

    // Back to "Portátil" with the single file on: the page explains why it cannot publish.
    ui.click("Runtime de destino");
    ui.click("Portátil");
    ui.wait_until("o aviso aparecer", |ui| {
        ui.publish_page(&project, |page| page.profile().unwrap().problem().is_some())
    });
    ui.shot("612-combinacao-invalida");
}

#[test]
#[ignore = "usa o SDK do .NET"]
fn publishes_to_the_folder_of_the_profile() {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine(\"oi\");\n");
    let project = folder.join("Loja.csproj");
    ui.act(PublishProject);
    ui.settle();
    ui.click("Adicionar perfil de publicação (Pasta)");
    ui.wait_until("o perfil aparecer", |ui| {
        ui.publish_page(&project, |page| page.profile().is_some())
    });
    ui.click("Publicar");
    ui.wait_until("a publicação terminar", |ui| {
        ui.publish_page(&project, |page| !matches!(page.state(), PublishState::Publishing))
    });
    let state = ui.publish_page(&project, |page| page.state().clone());
    let PublishState::Done(published) = state else { panic!("{state:?}\n{}", ui.output()) };
    assert!(published.join("Loja.dll").exists(), "{}", published.display());
    assert!(ui.output().contains("Publicado em"));
    ui.shot("613-publicado");
}

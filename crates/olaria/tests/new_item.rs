//! "Adicionar novo item" (OLARIA-012).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{cell::RefCell, rc::Rc};

use common::Ui;
use gpui_kit::{AppContext as _, Entity, ParentElement as _, component::WindowExt as _};
use olaria::views::new_item::{NewItemEvent, NewItemView, Offer};
use olaria_core::dotnet::{
    items::{TemplateId, available},
    msbuild::ProjectTraits,
};

/// The dialog alone, with made-up names, and the events it emits.
fn dialog(ui: &mut Ui) -> (Entity<NewItemView>, Rc<RefCell<Vec<NewItemEvent>>>) {
    dialog_for(ui, &ProjectTraits::default())
}

fn dialog_for(
    ui: &mut Ui,
    traits: &ProjectTraits,
) -> (Entity<NewItemView>, Rc<RefCell<Vec<NewItemEvent>>>) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let view = ui.with(|window, cx| {
        let offers = available(traits)
            .into_iter()
            .map(|template| Offer {
                template,
                suggested: format!("{}1{}", template.default_name, template.extension),
            })
            .collect();
        let view = cx.new(|cx| NewItemView::new(offers, "Loja / Modelos", window, cx));
        cx.subscribe(&view, move |_, event: &NewItemEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach();
        let content = view.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.w(gpui_kit::px(1040.)).title("Adicionar novo item").child(content.clone())
        });
        view
    });
    ui.settle();
    (view, events)
}

#[test]
fn search_arrows_and_enter_work_without_the_mouse() {
    let mut ui = Ui::new();
    let (view, events) = dialog(&mut ui);
    // As in Visual Studio, the "C#" node lists every model at first.
    assert!(ui.shows("Classe") && ui.shows("Arquivo de código") && ui.shows("Arquivo JSON"));
    ui.click("Código");
    assert!(ui.shows("Classe") && !ui.shows("Arquivo JSON"));

    ui.fill("new-item-search", "inter");
    assert!(ui.shows("Interface"));
    assert!(!ui.shows("Classe"));
    let selected = ui.with(|_, cx| view.read(cx).selected());
    assert_eq!(selected, Some(TemplateId::Interface));

    ui.fill("new-item-name", "IPedido");
    ui.press("enter");
    let last = events.borrow().last().cloned();
    assert_eq!(
        last,
        Some(NewItemEvent::Create { template: TemplateId::Interface, name: "IPedido".into() })
    );
}

#[test]
fn choosing_a_model_suggests_its_name_and_asks_for_the_preview() {
    let mut ui = Ui::new();
    let (view, events) = dialog(&mut ui);
    let name = |ui: &mut Ui| ui.with(|_, cx| view.read(cx).name(cx));
    assert_eq!(name(&mut ui), "Class1.cs");

    ui.click("Enumeração");
    assert_eq!(name(&mut ui), "Enum1.cs");
    let last = events.borrow().last().cloned();
    assert_eq!(
        last,
        Some(NewItemEvent::Preview { template: TemplateId::Enum, name: "Enum1.cs".into() })
    );

    ui.press("down");
    assert_eq!(ui.with(|_, cx| view.read(cx).selected()), Some(TemplateId::Record));

    ui.click("Dados");
    assert!(ui.shows("Arquivo de recursos") && !ui.shows("Classe"));

    // A click on the selected node closes it, and another one opens it again.
    ui.click("C#");
    ui.click("C#");
    assert!(!ui.shows("Dados"));
    ui.click("C#");
    assert!(ui.shows("Dados"));

    // A name typed by hand stays when the model changes.
    ui.fill("new-item-name", "Textos");
    ui.click("Arquivo JSON");
    assert_eq!(name(&mut ui), "Textos");
}

#[test]
fn errors_show_under_the_name_and_cancel_is_emitted() {
    let mut ui = Ui::new();
    let (view, events) = dialog(&mut ui);
    ui.with(|_, cx| {
        view.update(cx, |view, cx| {
            view.set_error(Some("Já existe Class1.cs nesta pasta.".into()), cx)
        })
    });
    ui.settle();
    let error = ui.with(|_, cx| view.read(cx).error().map(str::to_owned));
    assert_eq!(error.as_deref(), Some("Já existe Class1.cs nesta pasta."));

    ui.click("Cancelar");
    assert_eq!(events.borrow().last(), Some(&NewItemEvent::Cancel));
}

#[test]
fn web_projects_get_the_asp_net_core_node() {
    let mut ui = Ui::new();
    let traits = ProjectTraits { is_web: true, ..ProjectTraits::default() };
    let (view, _) = dialog_for(&mut ui, &traits);
    ui.click("ASP.NET Core");
    assert!(ui.shows("Controlador de API") && ui.shows("Componente Razor"));
    assert!(!ui.shows("Classe"));
    ui.click("Controlador de API");
    assert_eq!(ui.with(|_, cx| view.read(cx).selected()), Some(TemplateId::ApiController));
    ui.shot("88-novo-item-aspnet-core");
}

#[test]
fn changing_the_category_or_searching_updates_the_suggested_name() {
    let mut ui = Ui::new();
    let (view, events) = dialog(&mut ui);
    let name = |ui: &mut Ui| ui.with(|_, cx| view.read(cx).name(cx));
    assert_eq!(name(&mut ui), "Class1.cs");

    // Choosing another category selects its first model, and that model's name follows it.
    ui.click("Dados");
    assert_eq!(ui.with(|_, cx| view.read(cx).selected()), Some(TemplateId::Resources));
    assert_eq!(name(&mut ui), "Resource1.resx");

    // A search does the same.
    ui.fill("new-item-search", "json");
    assert_eq!(name(&mut ui), "JsonFile1.json");
    let last = events.borrow().last().cloned();
    assert_eq!(
        last,
        Some(NewItemEvent::Preview { template: TemplateId::Json, name: "JsonFile1.json".into() })
    );
}

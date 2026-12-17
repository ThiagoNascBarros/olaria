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
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let view = ui.with(|window, cx| {
        let offers = available(&ProjectTraits::default())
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
            dialog.title("Adicionar novo item").child(content.clone())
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
    assert!(ui.shows("Classe") && ui.shows("Arquivo de código vazio"));
    assert!(!ui.shows("Arquivo JSON"), "só a categoria Código aparece no começo");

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

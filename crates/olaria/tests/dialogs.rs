//! Questions with a name checked at each key (OLARIA-013 and OLARIA-014).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{cell::RefCell, rc::Rc};

use common::Ui;
use olaria::dialogs::{Validate, ask_name};

fn ask(
    ui: &mut Ui,
    initial: &str,
    select: Option<std::ops::Range<usize>>,
) -> Rc<RefCell<Option<Option<String>>>> {
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    let validate: Validate = Rc::new(|name: &str| match name {
        "" => Some("Digite um nome.".into()),
        "Modelos" => Some("Já existe Modelos aqui.".into()),
        _ => None,
    });
    let initial = initial.to_owned();
    ui.with(move |window, cx| {
        window
            .spawn(cx, async move |cx| {
                let name = ask_name("Nova pasta", "Criar", initial, select, validate, cx).await;
                *slot.borrow_mut() = Some(name);
            })
            .detach();
    });
    ui.settle();
    answer
}

#[test]
fn invalid_name_keeps_the_dialog_open() {
    let mut ui = Ui::new();
    let answer = ask(&mut ui, "NovaPasta1", None);
    assert!(ui.shows("Criar"));

    ui.fill("dialog-text", "Modelos");
    ui.press("enter");
    assert!(ui.shows("Criar"), "o nome repetido não fecha o diálogo");
    assert_eq!(*answer.borrow(), None);

    ui.fill("dialog-text", "Dominio");
    ui.click("Criar");
    assert_eq!(*answer.borrow(), Some(Some("Dominio".into())));
    assert!(!ui.shows("Criar"));
}

#[test]
fn only_the_part_before_the_extension_starts_selected() {
    let mut ui = Ui::new();
    let answer = ask(&mut ui, "Pedido.cs", Some(0..6));
    // Typing replaces the selection: the extension stays.
    ui.type_text("Encomenda");
    ui.press("enter");
    assert_eq!(*answer.borrow(), Some(Some("Encomenda.cs".into())));
}

#[test]
fn cancel_gives_nothing() {
    let mut ui = Ui::new();
    let answer = ask(&mut ui, "NovaPasta1", None);
    ui.click("Cancelar");
    assert_eq!(*answer.borrow(), Some(None));
}

fn ask_type(ui: &mut Ui) -> Rc<RefCell<Option<Option<bool>>>> {
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    ui.with(move |window, cx| {
        window
            .spawn(cx, async move |cx| {
                *slot.borrow_mut() = Some(olaria::dialogs::ask_rename_type("Pedido", 7, cx).await);
            })
            .detach();
    });
    ui.settle();
    answer
}

#[test]
fn renaming_the_type_has_three_answers() {
    let mut ui = Ui::new();
    for (button, expected) in [("Sim", Some(true)), ("Não", Some(false)), ("Cancelar", None)] {
        let answer = ask_type(&mut ui);
        assert!(ui.shows("Sim") && ui.shows("Não"));
        ui.click(button);
        assert_eq!(*answer.borrow(), Some(expected), "{button}");
        assert!(!ui.shows("Sim"));
    }
}

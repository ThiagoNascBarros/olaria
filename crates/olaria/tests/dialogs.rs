//! Questions to the user (OLARIA-014).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{cell::RefCell, rc::Rc};

use common::Ui;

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

#[test]
fn delete_asks_with_a_danger_button() {
    let mut ui = Ui::new();
    for (button, expected) in [("Excluir", true), ("Cancelar", false)] {
        let answer = Rc::new(RefCell::new(None));
        let slot = answer.clone();
        ui.with(move |window, cx| {
            window
                .spawn(cx, async move |cx| {
                    let confirmed = olaria::dialogs::confirm_delete("Pedido.cs", None, cx).await;
                    *slot.borrow_mut() = Some(confirmed);
                })
                .detach();
        });
        ui.settle();
        ui.click(button);
        assert_eq!(*answer.borrow(), Some(expected), "{button}");
    }
}

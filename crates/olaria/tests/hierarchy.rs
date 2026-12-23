//! The "Hierarquia" window (OLARIA-042) without a language server.
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use common::Ui;
use gpui_kit::{AppContext as _, Entity, Subscription};
use olaria::views::editor::{HierarchyEvent, HierarchyPanel};
use olaria_core::language::hierarchy::{Relation, items, links};
use serde_json::{Value, json};

fn raw(name: &str, line: u32) -> Value {
    let range = json!({
        "start": {"line": line, "character": 4}, "end": {"line": line, "character": 8},
    });
    json!({
        "name": name, "detail": "Loja.Pedido", "kind": 6, "uri": "file:///loja/Pedido.cs",
        "range": range, "selectionRange": range, "data": {"SymbolKeyData": name},
    })
}

type Events = Rc<RefCell<Vec<HierarchyEvent>>>;

fn open(ui: &mut Ui) -> (Entity<HierarchyPanel>, Events, Subscription) {
    let events = Events::default();
    let seen = events.clone();
    let (panel, subscription) = ui.with(|_, cx| {
        let panel = cx.new(|cx| HierarchyPanel::new("/loja".into(), cx));
        let subscription = cx.subscribe(&panel, move |_, event: &HierarchyEvent, _| {
            seen.borrow_mut().push(event.clone());
        });
        let root = items(&json!([raw("Pedido.Somar()", 3)])).remove(0);
        panel.update(cx, |panel, cx| panel.show(root, false, HashMap::new(), cx));
        (panel, subscription)
    });
    ui.settle();
    (panel, events, subscription)
}

fn labels(ui: &mut Ui, panel: &Entity<HierarchyPanel>) -> Vec<String> {
    ui.with(|_, cx| panel.read(cx).rows().into_iter().map(|row| row.label).collect())
}

#[test]
fn each_level_is_asked_when_it_opens() {
    let mut ui = Ui::new();
    let (panel, events, _following) = open(&mut ui);
    // The first group opens by itself.
    let Some(HierarchyEvent::Ask(round, question)) = events.borrow_mut().pop() else { panic!() };
    assert!(events.borrow().is_empty());
    assert_eq!(question.relation, Relation::CallsTo);
    let range = json!({"start": {"line": 20, "character": 8}, "end": {"line": 20, "character": 9}});
    let answer = json!([{"from": raw("Pedido.Fechar()", 18), "fromRanges": [range]}]);
    let calls = links(Relation::CallsTo, &question.item, &answer);
    ui.with(|_, cx| {
        panel.update(cx, |panel, cx| {
            // A late answer about what was there before is ignored.
            panel.answer(round + 1, &question, Vec::new(), HashMap::new(), cx);
            panel.answer(round, &question, calls, HashMap::new(), cx);
        });
    });
    ui.settle();
    assert_eq!(
        labels(&mut ui, &panel),
        [
            "Loja.Pedido.Somar()",
            "Chamadas para \"Somar\"",
            "Loja.Pedido.Fechar()",
            "Chamadas de \"Somar\"",
        ]
    );
    assert!(events.borrow().is_empty());

    // Opening the caller shows where it calls.
    let caller = ui.with(|_, cx| panel.read(cx).rows()[2].id);
    ui.with(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.select(caller, cx);
            panel.open_selected(cx);
        });
    });
    ui.settle();
    let last = events.borrow_mut().pop();
    assert_eq!(last, Some(HierarchyEvent::Open("/loja/Pedido.cs".into(), (20, 8))));

    ui.with(|_, cx| panel.update(cx, |panel, cx| panel.refresh(cx)));
    ui.settle();
    let last = events.borrow_mut().pop();
    let refresh =
        HierarchyEvent::Refresh { path: "/loja/Pedido.cs".into(), at: (3, 4), types: false };
    assert_eq!(last, Some(refresh));
}

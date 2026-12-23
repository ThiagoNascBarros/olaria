//! What is asked about the program outside the panels of variables: the DataTip under the mouse,
//! the ones fixed in the code and the lines of "Imediata".

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use gpui_kit::Context;
use olaria_core::debug::eval::{PinnedTip, Variable, assignment};

use super::Debugger;

/// The DataTip under the mouse.
#[derive(Debug, Clone)]
pub(super) struct Tip {
    pub(super) path: PathBuf,
    /// Of the expression in the text.
    pub(super) range: Range<usize>,
    pub(super) variable: Variable,
}

/// A DataTip fixed in the code.
#[derive(Debug, Clone)]
pub struct Pin {
    pub id: usize,
    pub tip: PinnedTip,
    /// The last value known.
    pub value: Variable,
}

/// A line typed in "Imediata".
#[derive(Debug, Clone)]
pub struct Evaluated {
    pub id: usize,
    pub text: String,
    /// `None` until the answer comes.
    pub result: Option<Variable>,
    pub(super) generation: usize,
}

impl Debugger {
    pub(super) fn tip_covers(&self, path: &Path, offset: usize) -> bool {
        self.tip.as_ref().is_some_and(|tip| tip.path == path && tip.range.contains(&offset))
    }

    pub(super) fn show_tip(
        &mut self,
        path: PathBuf,
        range: Range<usize>,
        variable: Variable,
        cx: &mut Context<Self>,
    ) {
        // Starts closed, whatever the one before was.
        self.expanded.retain(|key| !key.starts_with("dica/"));
        self.tip = Some(Tip { path, range, variable });
        cx.notify();
    }

    pub(super) fn close_tip(&mut self, cx: &mut Context<Self>) {
        if self.tip.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn evaluate_tip(&mut self, cx: &mut Context<Self>) {
        let Some(tip) = &self.tip else { return };
        let expression = tip.variable.name.clone();
        let Some(evaluating) = self.evaluate(&expression, "hover") else { return };
        cx.spawn(async move |this, cx| {
            let Ok(variable) = evaluating.await else { return };
            this.update(cx, |this, cx| {
                if let Some(tip) = this.tip.as_mut().filter(|tip| tip.variable.name == expression) {
                    tip.variable = variable;
                    this.load_expanded(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn pins(&self) -> &[Pin] {
        &self.pins
    }

    /// The ones kept from the last time.
    pub fn set_pins(&mut self, tips: Vec<PinnedTip>, cx: &mut Context<Self>) {
        self.pins.clear();
        for tip in tips {
            let value = Variable { name: tip.expression.clone(), ..Variable::default() };
            self.next_id += 1;
            self.pins.push(Pin { id: self.next_id, tip, value });
        }
        cx.notify();
    }

    /// Fixes the DataTip under the mouse on `line`.
    pub(super) fn pin_tip(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some(tip) = self.tip.take() else { return };
        let expression = tip.variable.name.clone();
        let is_there = self.pins.iter().any(|pin| {
            pin.tip.path == tip.path && pin.tip.line == line && pin.tip.expression == expression
        });
        if !is_there {
            self.next_id += 1;
            self.pins.push(Pin {
                id: self.next_id,
                tip: PinnedTip { path: tip.path, line, expression, comment: String::new() },
                value: tip.variable,
            });
        }
        cx.notify();
    }

    pub fn unpin(&mut self, id: usize, cx: &mut Context<Self>) {
        self.pins.retain(|pin| pin.id != id);
        cx.notify();
    }

    pub fn comment_pin(&mut self, id: usize, comment: String, cx: &mut Context<Self>) {
        if let Some(pin) = self.pins.iter_mut().find(|pin| pin.id == id)
            && pin.tip.comment != comment
        {
            pin.tip.comment = comment;
            cx.notify();
        }
    }

    pub(super) fn evaluate_pins(&mut self, cx: &mut Context<Self>) {
        if self.pins.is_empty() {
            return;
        }
        let generation = self.generation();
        let ids: Vec<_> = self.pins.iter().map(|pin| pin.id).collect();
        let expressions = self.pins.iter().map(|pin| pin.tip.expression.clone()).collect();
        let evaluating = self.evaluate_all(expressions);
        cx.spawn(async move |this, cx| {
            let values = evaluating.await;
            this.update(cx, |this, cx| {
                if this.generation() != generation {
                    return;
                }
                for (id, value) in ids.into_iter().zip(values) {
                    // Out of scope: the last value stays, as in Visual Studio.
                    if value.is_error() {
                        continue;
                    }
                    if let Some(pin) = this.pins.iter_mut().find(|pin| pin.id == id) {
                        pin.value = value;
                    }
                }
                this.load_expanded(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn immediate(&self) -> &[Evaluated] {
        &self.immediate
    }

    pub fn clear_immediate(&mut self, cx: &mut Context<Self>) {
        self.immediate.clear();
        cx.notify();
    }

    /// Runs a line of "Imediata": an expression, with or without `?`, or an assignment.
    pub fn run_immediate(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim().to_owned();
        let expression = text.trim_start_matches('?').trim_end_matches(';').trim().to_owned();
        if expression.is_empty() {
            return;
        }
        self.next_id += 1;
        let (id, generation) = (self.next_id, self.generation());
        self.immediate.push(Evaluated { id, text, result: None, generation });
        cx.notify();
        if self.stopped().is_none() {
            return self.answer(id, Variable::failed("", "O programa precisa estar parado"), cx);
        }
        let changing = assignment(&expression).map(|(target, value)| {
            let known = self.evaluate(target, "watch");
            (target.to_owned(), value.to_owned(), known)
        });
        let read = match &changing {
            Some((target, ..)) => target.clone(),
            None => expression,
        };
        cx.spawn(async move |this, cx| {
            if let Some((target, value, known)) = changing {
                // The type tells how the value is written.
                let known = match known {
                    Some(known) => known.await.ok(),
                    None => None,
                };
                let variable = known.unwrap_or_else(|| Variable {
                    expression: Some(target.clone()),
                    ..Variable::default()
                });
                let setting = this.update(cx, |this, cx| this.set_value(&variable, &value, cx));
                let Ok(setting) = setting else { return };
                if let Err(error) = setting.await {
                    this.update(cx, |this, cx| {
                        this.answer(id, Variable::failed(&target, &error), cx);
                    })
                    .ok();
                    return;
                }
            }
            let evaluating = this.update(cx, |this, _| this.evaluate(&read, "repl"));
            let result = match evaluating {
                Ok(Some(evaluating)) => match evaluating.await {
                    Ok(variable) => variable,
                    Err(error) => Variable::failed(&read, &error.to_string()),
                },
                _ => Variable::failed(&read, "O programa precisa estar parado"),
            };
            this.update(cx, |this, cx| {
                this.answer(id, result, cx);
                // A method may have changed anything.
                this.reload(cx);
            })
            .ok();
        })
        .detach();
    }

    fn answer(&mut self, id: usize, result: Variable, cx: &mut Context<Self>) {
        if let Some(line) = self.immediate.iter_mut().find(|line| line.id == id) {
            line.result = Some(result);
            cx.notify();
        }
    }
}

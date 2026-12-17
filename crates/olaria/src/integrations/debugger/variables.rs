//! Variables, watched expressions and evaluation.

use gpui_kit::Context;
use olaria_core::protocol::rpc::RpcError;
use serde_json::json;

use super::client::{load_variables, request};
use super::{Debugger, Stopped, Variable, VariableRow};

impl Debugger {
    /// Visible variables, with the fields of the expanded ones.
    pub fn locals(&self) -> Vec<VariableRow> {
        self.stopped().map(|stopped| self.rows(stopped, &stopped.locals)).unwrap_or_default()
    }

    pub fn watched(&self) -> Vec<VariableRow> {
        if let Some(stopped) = self.stopped()
            && stopped.watches.len() == self.watches.len()
        {
            return self.rows(stopped, &stopped.watches);
        }
        let unknown = |name: &String| VariableRow {
            variable: Variable {
                name: name.clone(),
                value: String::new(),
                kind: String::new(),
                reference: 0,
            },
            depth: 0,
            path: name.clone(),
            expanded: false,
        };
        self.watches.iter().map(unknown).collect()
    }

    pub(super) fn rows(&self, stopped: &Stopped, variables: &[Variable]) -> Vec<VariableRow> {
        let mut rows = Vec::new();
        let mut pending: Vec<_> =
            variables.iter().rev().map(|variable| (variable, 0, variable.name.clone())).collect();
        while let Some((variable, depth, path)) = pending.pop() {
            let expanded = variable.reference != 0 && self.expanded.contains(&path);
            if expanded {
                let children = stopped.children.get(&variable.reference).into_iter().flatten();
                pending.extend(
                    children
                        .rev()
                        .map(|child| (child, depth + 1, format!("{path}.{}", child.name))),
                );
            }
            rows.push(VariableRow { variable: variable.clone(), depth, path, expanded });
        }
        rows
    }

    pub fn toggle_variable(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_owned());
        }
        self.load_expanded(cx);
        cx.notify();
    }

    /// Fetches the fields of expanded variables that have not arrived yet, one level at a time.
    pub(super) fn load_expanded(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let Some(stopped) = &session.stopped else { return };
        let mut rows = self.locals();
        rows.extend(self.watched());
        let missing = rows
            .iter()
            .filter(|row| row.expanded)
            .map(|row| row.variable.reference)
            .find(|reference| !stopped.children.contains_key(reference));
        let Some(reference) = missing else { return };
        let (client, generation) = (session.client.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let children = load_variables(&client, reference).await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                if let Some(stopped) = this.stopped_mut() {
                    stopped.children.insert(reference, children);
                    this.load_expanded(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn add_watch(&mut self, expression: String, cx: &mut Context<Self>) {
        if !expression.is_empty() && !self.watches.contains(&expression) {
            self.watches.push(expression);
            self.evaluate_watches(cx);
            cx.notify();
        }
    }

    pub fn remove_watch(&mut self, expression: &str, cx: &mut Context<Self>) {
        self.watches.retain(|watch| watch != expression);
        if let Some(stopped) = self.stopped_mut() {
            stopped.watches.retain(|watch| watch.name != expression);
        }
        cx.notify();
    }

    pub(super) fn evaluate_watches(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let evaluating: Vec<_> = self
            .watches
            .iter()
            .filter_map(|watch| Some((watch.clone(), self.evaluate(watch, "watch")?)))
            .collect();
        cx.spawn(async move |this, cx| {
            let mut watches = Vec::new();
            for (name, evaluation) in evaluating {
                watches.push(match evaluation.await {
                    Ok(variable) => Variable { name, ..variable },
                    Err(error) => {
                        let value = error.to_string();
                        Variable { name, value, kind: String::new(), reference: 0 }
                    }
                });
            }
            this.update(cx, |this, cx| {
                if this.generation == generation
                    && let Some(stopped) = this.stopped_mut()
                {
                    stopped.watches = watches;
                    this.load_expanded(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Evaluates an expression in the selected stack frame. `None` while the program runs.
    pub(super) fn evaluate(
        &self,
        expression: &str,
        context: &str,
    ) -> Option<impl Future<Output = Result<Variable, RpcError>> + use<>> {
        let session = self.session.as_ref()?;
        let stopped = session.stopped.as_ref()?;
        let frame = stopped.frames.get(stopped.frame)?.id;
        let arguments = json!({"expression": expression, "frameId": frame, "context": context});
        let name = expression.to_owned();
        let evaluating = request(&session.client, "evaluate", arguments);
        Some(async move {
            let body = evaluating.await?;
            let text = |field: &str| body[field].as_str().unwrap_or_default().to_owned();
            Ok(Variable {
                name,
                value: text("result"),
                kind: text("type"),
                reference: body["variablesReference"].as_i64().unwrap_or_default(),
            })
        })
    }
}

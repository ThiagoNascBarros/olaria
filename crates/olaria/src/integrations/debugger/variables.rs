//! Variables, watched expressions and evaluation.

use gpui_kit::{AppContext as _, Context, SharedString, Task};
use olaria_core::{
    debug::{
        autos,
        eval::{Variable, explain, literal},
        visualize::{MAX_ROWS, Table},
    },
    protocol::rpc::RpcError,
};
use serde_json::json;

use super::{
    Debugger, DebuggerEvent, Stopped, Visual,
    client::{load_children, load_items, request},
};

/// Where a tree of variables is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tree {
    Autos,
    Locals,
    Watch,
    /// The DataTip under the mouse.
    Tip,
    /// A DataTip fixed in the code, by its number.
    Pin(usize),
    /// A line of "Imediata", by its number.
    Immediate(usize),
}

impl Tree {
    /// Keeps apart what is expanded in each place. The panels share it.
    fn prefix(self) -> String {
        match self {
            Self::Autos | Self::Locals | Self::Watch => String::new(),
            Self::Tip => "dica/".to_owned(),
            Self::Pin(id) => format!("fixado{id}/"),
            Self::Immediate(id) => format!("imediata{id}/"),
        }
    }
}

/// A row of the variables tree, already in display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableRow {
    pub variable: Variable,
    pub depth: usize,
    /// Path from the root, which stays valid at the next stop.
    pub path: String,
    /// The path, apart from the same one in other places.
    pub key: String,
    pub expanded: bool,
    /// The value is not the one of the previous stop.
    pub changed: bool,
}

impl Debugger {
    /// Visible variables, with the fields of the expanded ones.
    pub fn locals(&self) -> Vec<VariableRow> {
        self.rows(Tree::Locals)
    }

    pub fn autos(&self) -> Vec<VariableRow> {
        self.rows(Tree::Autos)
    }

    pub fn watched(&self) -> Vec<VariableRow> {
        self.rows(Tree::Watch)
    }

    /// The variables at the top of a tree.
    fn roots(&self, tree: Tree) -> Vec<Variable> {
        let stopped = self.stopped();
        match tree {
            Tree::Autos => stopped.map(|stopped| stopped.autos.clone()).unwrap_or_default(),
            Tree::Locals => stopped.map(|stopped| stopped.locals.clone()).unwrap_or_default(),
            Tree::Watch => match stopped {
                Some(stopped) if stopped.watches.len() == self.watches.len() => {
                    stopped.watches.clone()
                }
                _ => {
                    let unknown =
                        |name: &String| Variable { name: name.clone(), ..Variable::default() };
                    self.watches.iter().map(unknown).collect()
                }
            },
            Tree::Tip => self.tip.iter().map(|tip| tip.variable.clone()).collect(),
            Tree::Pin(id) => {
                let pin = self.pins.iter().find(|pin| pin.id == id);
                pin.map(|pin| vec![pin.value.clone()]).unwrap_or_default()
            }
            Tree::Immediate(id) => {
                let line = self.immediate.iter().find(|line| line.id == id);
                let result = line.and_then(|line| {
                    let mut result = line.result.clone()?;
                    // What is inside is only there while the program stays where it was.
                    if line.generation != self.generation() {
                        result.reference = 0;
                    }
                    Some(result)
                });
                result.into_iter().collect()
            }
        }
    }

    pub fn rows(&self, tree: Tree) -> Vec<VariableRow> {
        let prefix = tree.prefix();
        let stopped = self.stopped();
        let frame = stopped.and_then(Stopped::frame_name).unwrap_or_default();
        let mut rows = Vec::new();
        let roots = self.roots(tree);
        let mut pending: Vec<_> =
            roots.iter().rev().map(|variable| (variable, 0, variable.name.clone())).collect();
        while let Some((variable, depth, path)) = pending.pop() {
            let key = format!("{prefix}{path}");
            let expanded =
                stopped.is_some() && variable.reference != 0 && self.expanded.contains(&key);
            if let Some(stopped) = stopped.filter(|_| expanded) {
                let children = stopped.children.get(&variable.reference).into_iter().flatten();
                pending.extend(
                    children
                        .rev()
                        .map(|child| (child, depth + 1, format!("{path}.{}", child.name))),
                );
            }
            let seen = self.session().map(|session| &session.seen);
            let before = seen.and_then(|seen| seen.get(&format!("{frame}/{path}")));
            let changed = stopped.is_some() && before.is_some_and(|it| *it != variable.value);
            rows.push(VariableRow {
                variable: variable.clone(),
                depth,
                path,
                key,
                expanded,
                changed,
            });
        }
        rows
    }

    /// Keeps the values of this stop, before the program moves on.
    pub(super) fn remember(&mut self) {
        let Some(frame) = self.stopped().and_then(Stopped::frame_name).map(str::to_owned) else {
            return;
        };
        let mut trees = vec![Tree::Autos, Tree::Locals, Tree::Watch];
        trees.extend(self.pins.iter().map(|pin| Tree::Pin(pin.id)));
        let rows: Vec<_> = trees.into_iter().flat_map(|tree| self.rows(tree)).collect();
        let Some(session) = self.session_mut() else { return };
        for row in rows.into_iter().filter(|row| !row.variable.is_error()) {
            session.seen.insert(format!("{frame}/{}", row.path), row.variable.value);
        }
    }

    /// Expands or closes a row, by its key.
    pub fn toggle_variable(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(key) {
            self.expanded.insert(key.to_owned());
        }
        self.load_expanded(cx);
        cx.notify();
    }

    /// Fetches the fields of expanded variables that have not arrived yet, one level at a time.
    pub(super) fn load_expanded(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session() else { return };
        let Some(stopped) = &session.stopped else { return };
        let mut trees = vec![Tree::Autos, Tree::Locals, Tree::Watch, Tree::Tip];
        trees.extend(self.pins.iter().map(|pin| Tree::Pin(pin.id)));
        trees.extend(self.immediate.iter().map(|line| Tree::Immediate(line.id)));
        let missing = trees
            .into_iter()
            .flat_map(|tree| self.rows(tree))
            .filter(|row| row.expanded)
            .map(|row| row.variable)
            .find(|variable| !stopped.children.contains_key(&variable.reference));
        let Some(variable) = missing else { return };
        let (client, generation) = (session.client.clone(), self.generation());
        cx.spawn(async move |this, cx| {
            let children = load_children(&client, &variable).await;
            this.update(cx, |this, cx| {
                if this.generation() != generation {
                    return;
                }
                if let Some(stopped) = this.stopped_mut() {
                    stopped.children.insert(variable.reference, children);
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
        let generation = self.generation();
        let evaluating = self.evaluate_all(self.watches.clone());
        cx.spawn(async move |this, cx| {
            let watches = evaluating.await;
            this.update(cx, |this, cx| {
                if this.generation() == generation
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

    /// "Automáticos": what the current line and the one before use.
    pub(super) fn evaluate_autos(&mut self, cx: &mut Context<Self>) {
        let Some(stopped) = self.stopped() else { return };
        let Some((path, line)) = stopped.location().cloned() else { return };
        let (generation, frame) = (self.generation(), stopped.frame);
        let finding = cx.background_spawn(async move { autos_of(&path, line as usize) });
        cx.spawn(async move |this, cx| {
            let expressions = finding.await;
            let Ok(evaluating) = this.update(cx, |this, _| this.evaluate_all(expressions)) else {
                return;
            };
            let mut autos = evaluating.await;
            // Not declared yet, or out of scope.
            autos.retain(|variable| !variable.is_error());
            this.update(cx, |this, cx| {
                if this.generation() == generation
                    && let Some(stopped) =
                        this.stopped_mut().filter(|stopped| stopped.frame == frame)
                {
                    stopped.autos = autos;
                    this.load_expanded(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Evaluates one after the other, with the message in place of what failed.
    pub(super) fn evaluate_all(
        &self,
        expressions: Vec<String>,
    ) -> impl Future<Output = Vec<Variable>> + use<> {
        let evaluating: Vec<_> = expressions
            .into_iter()
            .filter_map(|text| Some((self.evaluate(&text, "watch")?, text)))
            .collect();
        async move {
            let mut values = Vec::new();
            for (evaluation, expression) in evaluating {
                values.push(match evaluation.await {
                    Ok(variable) => variable,
                    Err(error) => Variable::failed(&expression, &error.to_string()),
                });
            }
            values
        }
    }

    /// Evaluates an expression in the selected stack frame. `None` while the program runs.
    pub(super) fn evaluate(
        &self,
        expression: &str,
        context: &str,
    ) -> Option<impl Future<Output = Result<Variable, RpcError>> + use<>> {
        let session = self.session()?;
        let stopped = session.stopped.as_ref()?;
        let frame = stopped.frames.get(stopped.frame)?.id;
        let arguments = json!({"expression": expression, "frameId": frame, "context": context});
        let name = expression.to_owned();
        let evaluating = request(&session.client, "evaluate", arguments);
        Some(async move { Ok(Variable::from_evaluation(&name, &evaluating.await?)) })
    }

    /// Changes a value in the program, and reads everything again.
    pub fn set_value(
        &mut self,
        variable: &Variable,
        value: &str,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let target = self.session().and_then(|session| {
            let stopped = session.stopped.as_ref()?;
            Some((session.client.clone(), stopped.frames.get(stopped.frame)?.id))
        });
        let Some((client, frame)) = target else {
            return Task::ready(Err("O programa precisa estar parado".to_owned()));
        };
        let Some(expression) = variable.expression.clone() else {
            return Task::ready(Err("Este valor não pode ser alterado".to_owned()));
        };
        let arguments = json!({
            "expression": expression,
            "value": literal(&variable.kind, value),
            "frameId": frame,
        });
        let setting = request(&client, "setExpression", arguments);
        cx.spawn(async move |this, cx| {
            setting.await.map_err(|error| explain(&error.to_string()))?;
            this.update(cx, |this, cx| this.reload(cx)).ok();
            Ok(())
        })
    }

    /// After something may have changed the values.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        self.load_values(cx);
        self.evaluate_tip(cx);
    }

    /// Opens a text or a collection in its own tab.
    pub fn visualize(&mut self, variable: &Variable, cx: &mut Context<Self>) {
        let title = SharedString::from(
            variable.expression.clone().unwrap_or_else(|| variable.name.clone()),
        );
        if let Some(text) = variable.text() {
            return cx.emit(DebuggerEvent::Visualize(title, Visual::Text(text)));
        }
        let Some(session) = self.session() else { return };
        let (client, variable) = (session.client.clone(), variable.clone());
        cx.spawn(async move |this, cx| {
            let (items, more, _) = load_items(&client, &variable, MAX_ROWS).await;
            // Asked together, to not wait for each answer before the next request.
            let asked: Vec<_> = items
                .iter()
                .map(|item| {
                    let arguments = json!({"variablesReference": item.reference});
                    (item.reference != 0 && !item.is_collection())
                        .then(|| request(&client, "variables", arguments))
                })
                .collect();
            let mut rows = Vec::new();
            for (item, members) in items.into_iter().zip(asked) {
                let body = match members {
                    Some(members) => members.await.unwrap_or_default(),
                    None => serde_json::Value::Null,
                };
                let members = body["variables"].as_array().into_iter().flatten();
                rows.push((item, members.map(Variable::from_json).collect()));
            }
            let table = Visual::Table(Table::new(&rows), more);
            this.update(cx, |_, cx| cx.emit(DebuggerEvent::Visualize(title, table))).ok();
        })
        .detach();
    }
}

fn autos_of(path: &std::path::Path, line: usize) -> Vec<String> {
    let source = std::fs::read_to_string(path).unwrap_or_default();
    autos::expressions(&source, line)
}

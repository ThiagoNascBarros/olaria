//! The error list (OLARIA-045): joins the errors of the build with those of the C# server, and
//! does what the menu of a row asks.

use std::{collections::HashSet, path::Path};

use anyhow::Result;
use gpui_kit::{AppContext as _, Context, SharedString, Window};
use olaria_core::{
    editing::{document::Document, editorconfig_edit::new_file, edits::PositionEdit},
    language::{
        edit_plan::Operation,
        problem::Problem,
        problem_set::{Files, Known, ProblemSet, Scope},
        style_catalog::{Severity, rule_change},
    },
};

use super::{Workspace, editorconfig, marks::project_of, notify_error};
use crate::{
    integrations::language::{OpenTexts, plan},
    views::editor::ProblemsEvent,
};

impl Workspace {
    /// Joins the errors of the last build with the live ones.
    pub(super) fn update_problems(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let language = self.language.as_ref().map(|(language, _)| language.read(cx));
        let solution = editor.read(cx).solution();
        let placed = |mut problem: Problem| {
            problem.project = project_of(solution, &problem.path);
            problem
        };
        let build = self.run.problems.iter().cloned().map(placed).collect();
        let live = language.iter().flat_map(|it| it.problems()).cloned().map(placed).collect();
        let nothing = HashSet::new();
        let problems = ProblemSet::new(
            build,
            live,
            &Known {
                follows: &|path| language.is_some_and(|language| language.covers(path)),
                edited: &self.run.edited,
                build_only: language.map_or(&nothing, |language| language.build_only()),
            },
        );
        let whole = language.is_some_and(|language| language.analyzes_solution());
        let panel = editor.read(cx).problems().clone();
        panel.update(cx, |panel, cx| panel.set(problems, whole, cx));
        self.update_problem_files(cx);
    }

    /// What the scopes of the list are about, when the one in use needs it.
    pub(super) fn update_problem_files(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let editor = editor.read(cx);
        let panel = editor.problems().clone();
        if panel.read(cx).scope() == Scope::Solution {
            return;
        }
        let path = |panel: &gpui_kit::Entity<crate::views::editor::DocumentPanel>| {
            panel.read(cx).document().path().to_path_buf()
        };
        let current = editor.active().map(path);
        let files = Files {
            project: current.as_ref().and_then(|path| project_of(editor.solution(), path)),
            current,
            open: editor.documents().map(path).collect(),
            changed: self.git.changed.clone(),
        };
        panel.update(cx, |panel, cx| panel.set_files(files, cx));
    }

    /// An error of the build in a file being edited may be gone; only another build tells.
    pub(super) fn on_problem_file_edited(&mut self, path: &Path, cx: &mut Context<Self>) {
        let listed = self.run.problems.iter().any(|problem| problem.path == path);
        if listed && self.run.edited.insert(path.to_path_buf()) {
            self.update_problems(cx);
        }
    }

    pub(super) fn on_problems_event(
        &mut self,
        event: &ProblemsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            // The editor opens it.
            ProblemsEvent::Open(..) => {}
            ProblemsEvent::Scope => self.update_problem_files(cx),
            ProblemsEvent::Ask(problem) => self.offer_actions(problem, window, cx),
            ProblemsEvent::Suppress(action) => {
                let asking =
                    self.language.as_ref().and_then(|it| it.0.read(cx).suppression(action));
                self.change_code("Suprimir".into(), asking, false, window, cx);
            }
            ProblemsEvent::FixAll(title, params) => {
                let asking = self.language.as_ref().and_then(|it| it.0.read(cx).fix_all(params));
                self.change_code(
                    format!("Corrigir todos: {title}").into(),
                    asking,
                    true,
                    window,
                    cx,
                );
            }
            ProblemsEvent::SetSeverity(problem, severity) => {
                self.set_severity(&problem, severity, window, cx);
            }
        }
    }

    fn offer_actions(&mut self, problem: Problem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.editor().map(|editor| editor.read(cx).problems().downgrade()) else {
            return;
        };
        let asking = self.language.as_ref().and_then(|(it, _)| it.read(cx).offers(&problem));
        cx.spawn_in(window, async move |_, cx| {
            let offers = match asking {
                Some(asking) => asking.await,
                None => Default::default(),
            };
            panel.update_in(cx, |panel, window, cx| panel.offer(&problem, offers, window, cx)).ok();
        })
        .detach();
    }

    /// Applies what the server answers, or shows it first.
    fn change_code(
        &mut self,
        title: SharedString,
        asking: Option<impl Future<Output = Result<Vec<Operation>>> + 'static>,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(asking), Some((language, _))) = (asking, &self.language) else { return };
        let before = language.read(cx).open_texts(cx);
        cx.spawn_in(window, async move |this, cx| {
            let planned = async {
                let operations = asking.await?;
                cx.update(|_, cx| plan(operations, before, cx))?.await
            }
            .await;
            this.update_in(cx, |this, window, cx| match planned {
                Ok(plan) if !preview && !plan.is_empty() => this.apply_plan(plan, None, window, cx),
                planned => this.on_planned(title, None, planned.map(Some), true, window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Shows the line that goes to the nearest `.editorconfig`, or to a new one in the solution.
    fn set_severity(
        &mut self,
        problem: &Problem,
        severity: Severity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor() else { return };
        let root = editor.read(cx).solution().root.clone();
        let mut open = OpenTexts::new();
        for panel in editor.read(cx).documents() {
            let panel = panel.read(cx);
            if editorconfig::is_editorconfig(panel.document().path()) {
                open.insert(panel.document().path().to_path_buf(), panel.text(cx));
            }
        }
        let (code, file) = (problem.code.clone(), problem.path.clone());
        let title = format!("Definir severidade de {code}");
        cx.spawn_in(window, async move |this, cx| {
            let texts = open.clone();
            let writing = cx.background_spawn(async move {
                severity_change(&file, &root, &code, severity, &texts)
            });
            let planned = match writing.await {
                Ok(operations) => match cx.update(|_, cx| plan(operations, open, cx)) {
                    Ok(planning) => planning.await,
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            this.update_in(cx, |this, window, cx| match planned {
                Ok(plan) => this.on_planned(title.into(), None, Ok(Some(plan)), true, window, cx),
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }
}

fn severity_change(
    file: &Path,
    root: &Path,
    code: &str,
    severity: Severity,
    open: &OpenTexts,
) -> Result<Vec<Operation>> {
    let folders = file.ancestors().skip(1).take_while(|folder| folder.starts_with(root));
    let found = folders.map(|folder| folder.join(editorconfig::NAME)).find(|path| path.is_file());
    let change = rule_change(code, Some(severity));
    let Some(path) = found else {
        let path = root.join(editorconfig::NAME);
        let edit = PositionEdit { range: (0, 0)..(0, 0), new_text: change.apply(&new_file()) };
        return Ok(vec![Operation::Create(path.clone()), Operation::Edit(path, vec![edit])]);
    };
    let text = match open.get(&path) {
        Some(text) => text.to_string(),
        None => Document::open(&path)?.1,
    };
    let end = (text.matches('\n').count() as u32 + 1, 0);
    let edit = PositionEdit { range: (0, 0)..end, new_text: change.apply(&text) };
    Ok(vec![Operation::Edit(path, vec![edit])])
}

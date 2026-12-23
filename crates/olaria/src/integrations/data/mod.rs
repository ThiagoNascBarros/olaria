//! Editors of JSON, YAML, XML and Markdown (OLARIA-039): the schema of each file, errors while
//! typing, completions and hints, all computed by the Olaria itself.

mod provider;

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, Subscription, Task, WeakEntity,
    component::input::{InputEvent, Rope, RopeExt as _},
};
use lsp_types::{Diagnostic, DiagnosticSeverity};
use olaria_core::language::data::{
    DataKind, DataProblem, Severity, json,
    schema::Schema,
    schemas::{self, Entry},
    xml, yaml,
};

use crate::views::editor::{DocumentPanel, MarkdownBar, SchemaBar};

/// Waits this long after a key before checking, so fast typing checks once.
const CHECK_DELAY: Duration = Duration::from_millis(300);
/// Bigger files are not checked while typing, so the editor does not slow down.
const MAX_CHECKED: usize = 5 * 1024 * 1024;

/// Which schema the file follows.
#[derive(Clone)]
pub enum SchemaSource {
    Embedded(&'static Entry),
    /// A `$schema` that points to a file next to the document.
    File(PathBuf, Arc<Schema>),
}

impl SchemaSource {
    /// As the schema bar shows it: "appsettings.json (SchemaStore)".
    pub fn label(&self) -> String {
        match self {
            Self::Embedded(entry) => format!("{} ({})", entry.name, entry.source),
            Self::File(path, _) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name} (arquivo)")
            }
        }
    }

    pub fn schema(&self) -> Arc<Schema> {
        match self {
            Self::Embedded(entry) => entry.schema(),
            Self::File(_, schema) => schema.clone(),
        }
    }
}

/// The data editor of one tab.
pub struct DataSupport {
    kind: DataKind,
    path: PathBuf,
    panel: WeakEntity<DocumentPanel>,
    /// Chosen in the schema bar: `Some(None)` is "Nenhum". `None` follows the file.
    chosen: Option<Option<&'static Entry>>,
    found: Option<SchemaSource>,
    checking: Option<Task<()>>,
    _subscription: Subscription,
}

impl DataSupport {
    /// Gives the tab its data editor, if the file is JSON, YAML, XML or Markdown.
    pub fn attach(panel: &Entity<DocumentPanel>, cx: &mut App) {
        let path = panel.read(cx).document().path().to_path_buf();
        let Some(kind) = DataKind::of(&path) else { return };
        let editor = panel.read(cx).editor().clone();
        let support = cx.new(|cx| {
            let subscription =
                cx.subscribe(&editor, |this: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.check(CHECK_DELAY, cx);
                    }
                });
            let found = schemas::for_file(&path).map(SchemaSource::Embedded);
            Self {
                kind,
                path: path.clone(),
                panel: panel.downgrade(),
                chosen: None,
                found,
                checking: None,
                _subscription: subscription,
            }
        });
        if kind != DataKind::Markdown {
            let provider = Rc::new(provider::DataProvider { support: support.clone() });
            editor.update(cx, |editor, _| {
                let lsp = editor.lsp_mut();
                lsp.completion_provider = Some(provider.clone());
                lsp.hover_provider = Some(provider);
            });
        }
        let header = match kind {
            DataKind::Json { .. } | DataKind::Yaml => {
                Some(cx.new(|cx| SchemaBar::new(support.clone(), cx)).into())
            }
            DataKind::Markdown => Some(cx.new(|cx| MarkdownBar::new(panel.downgrade(), cx)).into()),
            DataKind::Xml { .. } => None,
        };
        panel.update(cx, |panel, cx| panel.set_header(header, support.clone().into(), cx));
        support.update(cx, |support, cx| support.check(Duration::ZERO, cx));
    }

    pub fn kind(&self) -> DataKind {
        self.kind
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The schema in use, chosen or found.
    pub fn source(&self) -> Option<SchemaSource> {
        match self.chosen {
            Some(chosen) => chosen.map(SchemaSource::Embedded),
            None => self.found.clone(),
        }
    }

    pub fn schema(&self) -> Option<Arc<Schema>> {
        self.source().map(|source| source.schema())
    }

    /// The schema bar's choice. `None` goes back to the schema of the file.
    pub fn choose(&mut self, chosen: Option<Option<&'static Entry>>, cx: &mut Context<Self>) {
        self.chosen = chosen;
        cx.notify();
        self.check(Duration::ZERO, cx);
    }

    pub fn is_chosen(&self) -> bool {
        self.chosen.is_some()
    }

    /// Checks the text after `delay`, in the background, and shows the errors.
    pub fn check(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.upgrade() else { return };
        if self.kind == DataKind::Markdown {
            return;
        }
        let text = panel.read(cx).text(cx).to_string();
        let (kind, path, chosen) = (self.kind, self.path.clone(), self.chosen);
        let timer = cx.background_executor().timer(delay);
        self.checking = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let checked = cx
                .background_spawn(async move {
                    let found = find_schema(kind, &path, &text)
                        .or_else(|| schemas::for_file(&path).map(SchemaSource::Embedded));
                    let source = match chosen {
                        Some(chosen) => chosen.map(SchemaSource::Embedded),
                        None => found.clone(),
                    };
                    let problems = problems_of(kind, &text, source.map(|source| source.schema()));
                    (text, found, problems)
                })
                .await;
            let (text, found, problems) = checked;
            this.update(cx, |this, cx| {
                let changed = match (&this.found, &found) {
                    (Some(old), Some(new)) => old.label() != new.label(),
                    (old, new) => old.is_some() != new.is_some(),
                };
                if changed {
                    this.found = found;
                    cx.notify();
                }
                let Some(panel) = this.panel.upgrade() else { return };
                // Typed meanwhile: the next check shows the right lines.
                if panel.read(cx).text(cx) != text.as_str() {
                    return;
                }
                let rope = panel.read(cx).editor().read(cx).text().clone();
                let diagnostics =
                    problems.iter().map(|problem| diagnostic(&rope, problem)).collect();
                panel.update(cx, |panel, cx| panel.set_diagnostics(diagnostics, cx));
            })
            .ok();
        }));
    }
}

/// The schema the file asks for with `$schema`, embedded or in a file next to it.
fn find_schema(kind: DataKind, path: &Path, text: &str) -> Option<SchemaSource> {
    let DataKind::Json { comments } = kind else { return None };
    if text.len() > MAX_CHECKED {
        return None;
    }
    let (root, _) = json::parse(text, comments);
    let reference = json::schema_reference(root.as_ref()?)?;
    if let Some(entry) = schemas::for_reference(reference) {
        return Some(SchemaSource::Embedded(entry));
    }
    if reference.contains("://") {
        return None;
    }
    let file = path.parent()?.join(reference);
    let schema = Schema::parse(&read_schema(&file)?)?;
    Some(SchemaSource::File(file, Arc::new(schema)))
}

fn read_schema(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// The errors of the text and, with a schema, what does not follow it.
fn problems_of(kind: DataKind, text: &str, schema: Option<Arc<Schema>>) -> Vec<DataProblem> {
    if text.len() > MAX_CHECKED {
        return Vec::new();
    }
    let (root, mut problems) = match kind {
        DataKind::Json { comments } => json::parse(text, comments),
        DataKind::Yaml => yaml::parse(text),
        DataKind::Xml { .. } => return xml::check(text).into_iter().collect(),
        DataKind::Markdown => return Vec::new(),
    };
    if let (Some(root), Some(schema)) = (root, schema) {
        problems.extend(schema.validate(&root));
    }
    problems
}

fn diagnostic(text: &Rope, problem: &DataProblem) -> Diagnostic {
    let start = text.offset_to_position(problem.range.start.min(text.len()));
    let mut end = text.offset_to_position(problem.range.end.min(text.len()));
    // An empty range would not show the wavy line.
    if end == start {
        end.character += 1;
    }
    Diagnostic {
        range: lsp_types::Range::new(start, end),
        severity: Some(match problem.severity {
            Severity::Error => DiagnosticSeverity::ERROR,
            Severity::Warning => DiagnosticSeverity::WARNING,
            Severity::Info => DiagnosticSeverity::INFORMATION,
        }),
        source: Some("Olaria".into()),
        message: problem.message.clone(),
        ..Default::default()
    }
}

/// "Formatar documento" of a JSON or XML file, with the tab's indentation. `None` for other
/// files; an error when the text has syntax errors.
pub fn format(
    panel: &Entity<DocumentPanel>,
    window: &mut gpui_kit::Window,
    cx: &mut App,
) -> Option<Result<(), String>> {
    let kind = DataKind::of(panel.read(cx).document().path())?;
    let (size, hard_tabs) = panel.read(cx).indent(cx);
    let indent = if hard_tabs { "\t".to_owned() } else { " ".repeat(size) };
    let text = panel.read(cx).text(cx).to_string();
    let formatted = match kind {
        DataKind::Json { comments } => json::format(&text, comments, &indent),
        DataKind::Xml { .. } => xml::format(&text, &indent),
        DataKind::Yaml | DataKind::Markdown => return None,
    };
    let Some(formatted) = formatted else {
        return Some(Err("O documento tem erros de sintaxe e não foi formatado.".to_owned()));
    };
    if formatted != text {
        let editor = panel.read(cx).editor().clone();
        editor.update(cx, |editor, cx| {
            let rope = editor.text();
            let range = lsp_types::Range::new(
                rope.offset_to_position(0),
                rope.offset_to_position(rope.len()),
            );
            editor.apply_lsp_edits(
                &vec![lsp_types::TextEdit { range, new_text: formatted }],
                window,
                cx,
            );
        });
    }
    Some(Ok(()))
}

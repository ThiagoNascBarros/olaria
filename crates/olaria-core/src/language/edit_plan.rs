//! What a refactoring changes, file by file, before it is applied (OLARIA-043): the language
//! server's `WorkspaceEdit` becomes changes that can be shown, unticked and written.

use std::{
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
};

use serde_json::Value;
use similar::{DiffOp, TextDiff};

use super::csharp::uri_to_path;
use crate::{
    editing::{
        document::{Document, DocumentError, IfChanged, LineEnding},
        edits::{self, PositionEdit},
    },
    support::fs::write_atomic,
};

#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("O C# respondeu com uma mudança que a Olaria ainda não sabe fazer ({0}).")]
    Unsupported(String),
    #[error("Não foi possível ler {}.", .0.display())]
    Unreadable(PathBuf),
    #[error("{} já existe.", .0.display())]
    Exists(PathBuf),
    #[error("{} mudou depois da prévia. Nada foi alterado.", .0.display())]
    Changed(PathBuf),
    #[error("Não foi possível criar ou mover {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Document(#[from] DocumentError),
}

/// One step of a `WorkspaceEdit`. They run in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    Edit(PathBuf, Vec<PositionEdit>),
    Create(PathBuf),
    Rename(PathBuf, PathBuf),
}

/// Reads a `WorkspaceEdit`, with `documentChanges` or the older `changes`.
pub fn operations(edit: &Value) -> Result<Vec<Operation>, PlanError> {
    let unsupported = |what: &Value| PlanError::Unsupported(what.to_string());
    let path = |uri: &Value| uri.as_str().and_then(uri_to_path).ok_or_else(|| unsupported(uri));
    let mut operations = Vec::new();
    for (uri, edits) in edit["changes"].as_object().into_iter().flatten() {
        operations.push(Operation::Edit(path(&Value::from(uri.as_str()))?, position_edits(edits)));
    }
    for change in edit["documentChanges"].as_array().into_iter().flatten() {
        operations.push(match change["kind"].as_str() {
            None => {
                let file = path(&change["textDocument"]["uri"])?;
                Operation::Edit(file, position_edits(&change["edits"]))
            }
            Some("create") => Operation::Create(path(&change["uri"])?),
            Some("rename") => Operation::Rename(path(&change["oldUri"])?, path(&change["newUri"])?),
            Some(_) => return Err(unsupported(&change["kind"])),
        });
    }
    Ok(operations)
}

fn position_edits(edits: &Value) -> Vec<PositionEdit> {
    let number = |value: &Value| value.as_u64().unwrap_or_default() as u32;
    let position = |value: &Value| (number(&value["line"]), number(&value["character"]));
    let edits = edits.as_array().into_iter().flatten();
    edits
        .map(|edit| PositionEdit {
            range: position(&edit["range"]["start"])..position(&edit["range"]["end"]),
            new_text: edit["newText"].as_str().unwrap_or_default().replace("\r\n", "\n"),
        })
        .collect()
}

/// The files as they become while operations run, without touching the disk.
#[derive(Debug, Clone, Default)]
pub struct Draft {
    files: Vec<DraftFile>,
}

#[derive(Debug, Clone)]
struct DraftFile {
    path: PathBuf,
    /// Where the file is today; `None` when it does not exist yet.
    from: Option<PathBuf>,
    before: String,
    after: String,
}

impl Draft {
    /// Runs the operations. `read` gives the current text of a file, with lines ending in `\n`.
    /// Called again, the positions are those of the texts the first operations left.
    pub fn run(
        &mut self,
        operations: Vec<Operation>,
        read: impl Fn(&Path) -> Option<String>,
    ) -> Result<(), PlanError> {
        for operation in operations {
            match operation {
                Operation::Edit(path, changes) => {
                    let file = self.file(&path, &read)?;
                    file.after = edits::apply(&file.after, &changes);
                }
                Operation::Create(path) => {
                    if self.files.iter().any(|file| file.path == path) || read(&path).is_some() {
                        return Err(PlanError::Exists(path));
                    }
                    let (before, after) = Default::default();
                    self.files.push(DraftFile { path, from: None, before, after });
                }
                Operation::Rename(from, to) => self.file(&from, &read)?.path = to,
            }
        }
        Ok(())
    }

    fn file(
        &mut self,
        path: &Path,
        read: impl Fn(&Path) -> Option<String>,
    ) -> Result<&mut DraftFile, PlanError> {
        let index = match self.files.iter().position(|file| file.path == path) {
            Some(index) => index,
            None => {
                let text = read(path).ok_or_else(|| PlanError::Unreadable(path.to_path_buf()))?;
                self.files.push(DraftFile {
                    path: path.to_path_buf(),
                    from: Some(path.to_path_buf()),
                    before: text.clone(),
                    after: text,
                });
                self.files.len() - 1
            }
        };
        Ok(&mut self.files[index])
    }

    /// The text a file has at this point, if an operation touched it.
    pub fn text(&self, path: &Path) -> Option<&str> {
        self.files.iter().find(|file| file.path == path).map(|file| file.after.as_str())
    }

    /// What to show and apply. Files that end up as they were stay out.
    pub fn plan(self) -> EditPlan {
        let files = self.files.into_iter().map(|file| {
            let changes = match file.from {
                None => vec![Change {
                    range: 0..0,
                    line: 0,
                    removed: String::new(),
                    added: file.after,
                    enabled: true,
                }],
                Some(_) => changes(&file.before, &file.after),
            };
            let kind = match file.from {
                None => FileKind::Created,
                Some(from) if from != file.path => FileKind::Moved { from, enabled: true },
                Some(_) => FileKind::Changed,
            };
            FilePlan { path: file.path, kind, before: file.before, changes }
        });
        let mut files: Vec<_> = files
            .filter(|file| file.kind != FileKind::Changed || !file.changes.is_empty())
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        EditPlan { files }
    }
}

/// The groups of neighbouring lines that differ.
fn changes(before: &str, after: &str) -> Vec<Change> {
    let diff = TextDiff::from_lines(before, after);
    let starts = |text: &str| -> Vec<usize> {
        let mut starts = vec![0];
        starts.extend(text.split_inclusive('\n').scan(0, |at, line| {
            *at += line.len();
            Some(*at)
        }));
        starts
    };
    let (old_starts, new_starts) = (starts(before), starts(after));
    diff.ops()
        .iter()
        .filter(|op| !matches!(op, DiffOp::Equal { .. }))
        .map(|op| {
            let (old, new) = (op.old_range(), op.new_range());
            let range = old_starts[old.start]..old_starts[old.end];
            Change {
                line: old.start as u32,
                removed: before[range.clone()].to_owned(),
                added: after[new_starts[new.start]..new_starts[new.end]].to_owned(),
                range,
                enabled: true,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditPlan {
    pub files: Vec<FilePlan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileKind {
    Changed,
    Created,
    /// The box of the move is apart from those of the text.
    Moved {
        from: PathBuf,
        enabled: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePlan {
    /// Where the file ends up.
    pub path: PathBuf,
    pub kind: FileKind,
    /// The text the changes are about.
    pub before: String,
    pub changes: Vec<Change>,
}

/// Whole lines that go out and in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Bytes of the text before.
    pub range: Range<usize>,
    /// First line in the text before, starting at 0.
    pub line: u32,
    pub removed: String,
    pub added: String,
    pub enabled: bool,
}

impl EditPlan {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Whether it goes beyond editing one file, which is what asks for a preview.
    pub fn is_wide(&self) -> bool {
        self.files.len() > 1 || self.files.iter().any(|file| file.kind != FileKind::Changed)
    }

    /// Only what is ticked. A move that is not leaves the file where it is.
    pub fn enabled(&self) -> Self {
        let files = self.files.iter().filter_map(|file| {
            let mut file = file.clone();
            file.changes.retain(|change| change.enabled);
            if let FileKind::Moved { from, enabled: false } = file.kind {
                file.path = from;
                file.kind = FileKind::Changed;
            }
            let is_move = matches!(file.kind, FileKind::Moved { .. });
            (is_move || !file.changes.is_empty()).then_some(file)
        });
        Self { files: files.collect() }
    }

    /// Ticked and total boxes.
    pub fn count(&self) -> (usize, usize) {
        self.files.iter().map(FilePlan::count).fold((0, 0), |(a, b), (c, d)| (a + c, b + d))
    }
}

impl FilePlan {
    /// Where the file is today.
    pub fn source(&self) -> &Path {
        match &self.kind {
            FileKind::Moved { from, .. } => from,
            _ => &self.path,
        }
    }

    pub fn count(&self) -> (usize, usize) {
        let moved = match self.kind {
            FileKind::Moved { enabled, .. } => (usize::from(enabled), 1),
            _ => (0, 0),
        };
        let ticked = self.changes.iter().filter(|change| change.enabled).count();
        (moved.0 + ticked, moved.1 + self.changes.len())
    }

    pub fn set_enabled(&mut self, on: bool) {
        if let FileKind::Moved { enabled, .. } = &mut self.kind {
            *enabled = on;
        }
        self.changes.iter_mut().for_each(|change| change.enabled = on);
    }

    /// The ticked changes, as edits of the text before.
    pub fn byte_edits(&self) -> Vec<(Range<usize>, String)> {
        let ticked = self.changes.iter().filter(|change| change.enabled);
        ticked.map(|change| (change.range.clone(), change.added.clone())).collect()
    }

    pub fn after(&self) -> String {
        crate::editing::replace::apply_edits(&self.before, &self.byte_edits())
    }
}

/// A line of the picture of a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLine {
    Same(String),
    Removed(String),
    Added(String),
    /// Lines left out between two changes.
    Gap,
}

const CONTEXT: usize = 3;

impl FilePlan {
    /// What goes out and in, with the lines around it. `only` one change, or all of them.
    pub fn diff(&self, only: Option<usize>) -> Vec<DiffLine> {
        let own = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
        let before: Vec<&str> = self.before.lines().collect();
        let mut lines = Vec::new();
        // The first line not shown yet.
        let mut shown = 0;
        for (index, change) in self.changes.iter().enumerate() {
            if only.is_some_and(|only| only != index) {
                continue;
            }
            let (removed, start) = (own(&change.removed), change.line as usize);
            let from = start.saturating_sub(CONTEXT).max(shown);
            if from > shown && !lines.is_empty() {
                lines.push(DiffLine::Gap);
            }
            lines.extend(before[from..start].iter().map(|line| DiffLine::Same((*line).into())));
            let end = start + removed.len();
            lines.extend(removed.into_iter().map(DiffLine::Removed));
            lines.extend(own(&change.added).into_iter().map(DiffLine::Added));
            let next = match only {
                Some(_) => before.len(),
                None => self.changes.get(index + 1).map_or(before.len(), |next| next.line as usize),
            };
            shown = (end + CONTEXT).min(next);
            lines.extend(before[end..shown].iter().map(|line| DiffLine::Same((*line).into())));
        }
        lines
    }
}

/// What puts one written file back.
enum Undo {
    Restore(PathBuf, Vec<u8>),
    Remove(PathBuf),
    RemoveFolder(PathBuf),
    MoveBack { from: PathBuf, to: PathBuf },
}

impl Undo {
    fn run(self) {
        // A failure here has nothing left to try; the error that started it is what is reported.
        match self {
            Self::Restore(path, bytes) => write_atomic(&path, &bytes).ok(),
            Self::Remove(path) => fs::remove_file(path).ok(),
            Self::RemoveFolder(path) => fs::remove_dir(path).ok(),
            Self::MoveBack { from, to } => fs::rename(to, from).ok(),
        };
    }
}

/// Writes the files, or none: a failure puts back the ones already written. New files get
/// `line_ending`; the others keep their encoding and line endings.
pub fn write(files: &[FilePlan], line_ending: LineEnding) -> Result<(), PlanError> {
    let mut done = Vec::new();
    for file in files {
        if let Err(error) = write_file(file, line_ending, &mut done) {
            done.into_iter().rev().for_each(Undo::run);
            return Err(error);
        }
    }
    Ok(())
}

fn write_file(
    file: &FilePlan,
    line_ending: LineEnding,
    done: &mut Vec<Undo>,
) -> Result<(), PlanError> {
    let source = file.source();
    if source != file.path || file.kind == FileKind::Created {
        if file.path.exists() {
            return Err(PlanError::Exists(file.path.clone()));
        }
        create_folders(&file.path, done)?;
    }
    if file.kind == FileKind::Created {
        let (mut document, _) = Document::open_or_create(&file.path)?;
        done.push(Undo::Remove(file.path.clone()));
        document.set_line_ending(line_ending);
        return Ok(document.save(&file.after(), IfChanged::Fail)?);
    }
    let io = |source| PlanError::Io { path: file.path.clone(), source };
    if !file.changes.is_empty() {
        let bytes = fs::read(source).map_err(io)?;
        let (mut document, text) = Document::open(source)?;
        if text != file.before {
            return Err(PlanError::Changed(source.to_path_buf()));
        }
        document.save(&file.after(), IfChanged::Fail)?;
        done.push(Undo::Restore(source.to_path_buf(), bytes));
    }
    if source != file.path {
        fs::rename(source, &file.path).map_err(io)?;
        done.push(Undo::MoveBack { from: source.to_path_buf(), to: file.path.clone() });
    }
    Ok(())
}

fn create_folders(path: &Path, done: &mut Vec<Undo>) -> Result<(), PlanError> {
    let missing = path.ancestors().skip(1).take_while(|folder| !folder.exists());
    for folder in missing.collect::<Vec<_>>().into_iter().rev() {
        fs::create_dir(folder)
            .map_err(|source| PlanError::Io { path: folder.to_path_buf(), source })?;
        done.push(Undo::RemoveFolder(folder.to_path_buf()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const VENDA: &str = "namespace Loja.Errado;\n\npublic class Venda\n{\n    public decimal total;\n\n    public decimal Fechar(decimal taxa)\n    {\n        var bruto = total * 2;\n        var liquido = bruto - taxa;\n        Console.WriteLine(liquido);\n        return liquido * 1.5m;\n    }\n}\n";
    const USO: &str = "namespace Loja;\n\npublic class Uso\n{\n    public decimal Ver(Loja.Errado.Venda v) => v.total + 1;\n}\n";

    /// The file of the Roslyn answers below, copied from the server (5.13).
    fn read(path: &Path) -> Option<String> {
        match path.to_str()? {
            "/l/Venda.cs" => Some(VENDA.into()),
            "/l/Uso.cs" => Some(USO.into()),
            _ => None,
        }
    }

    fn planned(edit: Value) -> EditPlan {
        let mut draft = Draft::default();
        draft.run(operations(&edit).unwrap(), read).unwrap();
        draft.plan()
    }

    fn encapsulate() -> EditPlan {
        planned(json!({"documentChanges": [
            {"textDocument": {"version": null, "uri": "file:///l/Venda.cs"}, "edits": [
                {"range": {"start": {"line": 4, "character": 5}, "end": {"line": 4, "character": 25}},
                 "newText": "rivate decimal total;\n\n    public decimal Total { get => total; set => total = value; }"},
                {"range": {"start": {"line": 8, "character": 20}, "end": {"line": 8, "character": 21}}, "newText": "T"},
            ]},
            {"textDocument": {"version": null, "uri": "file:///l/Uso.cs"}, "edits": [
                {"range": {"start": {"line": 4, "character": 49}, "end": {"line": 4, "character": 50}}, "newText": "T"},
            ]},
        ]}))
    }

    #[test]
    fn small_edits_show_as_whole_lines() {
        let plan = encapsulate();
        assert!(plan.is_wide());
        let names: Vec<_> = plan.files.iter().map(|file| file.path.to_str().unwrap()).collect();
        assert_eq!(names, ["/l/Uso.cs", "/l/Venda.cs"]);
        let change = &plan.files[0].changes[0];
        assert_eq!(change.removed, "    public decimal Ver(Loja.Errado.Venda v) => v.total + 1;\n");
        assert_eq!(change.added, "    public decimal Ver(Loja.Errado.Venda v) => v.Total + 1;\n");
        assert_eq!((change.line, plan.files[1].changes.len()), (4, 2));
        assert!(plan.files[1].after().contains("var bruto = Total * 2;"));
    }

    #[test]
    fn unticked_changes_are_left_out() {
        let mut plan = encapsulate();
        plan.files[1].changes[1].enabled = false;
        plan.files[0].set_enabled(false);
        assert_eq!(plan.count(), (1, 3));
        let enabled = plan.enabled();
        assert_eq!(enabled.files.len(), 1);
        let after = enabled.files[0].after();
        assert!(after.contains("public decimal Total {") && after.contains("bruto = total * 2;"));
    }

    fn extract_and_move() -> EditPlan {
        let mut draft = Draft::default();
        let extract = json!({"documentChanges": [
            {"textDocument": {"version": null, "uri": "file:///l/Venda.cs"}, "edits": [
                {"range": {"start": {"line": 2, "character": 7}, "end": {"line": 2, "character": 7}},
                 "newText": "interface IVenda\n{\n    decimal Fechar(decimal taxa);\n}\n\npublic "},
                {"range": {"start": {"line": 2, "character": 18}, "end": {"line": 2, "character": 18}},
                 "newText": " : IVenda"},
            ]},
        ]});
        draft.run(operations(&extract).unwrap(), read).unwrap();
        let venda = Path::new("/l/Venda.cs");
        assert!(draft.text(venda).unwrap().contains("public interface IVenda\n{"));
        let moving = json!({"documentChanges": [
            {"kind": "create", "uri": "file:///l/IVenda.cs"},
            {"textDocument": {"version": null, "uri": "file:///l/IVenda.cs"}, "edits": [
                {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
                 "newText": "namespace Loja.Errado;\n\npublic interface IVenda\n{\n    decimal Fechar(decimal taxa);\n}\n"},
            ]},
            {"textDocument": {"version": null, "uri": "file:///l/Venda.cs"}, "edits": [
                {"range": {"start": {"line": 1, "character": 0}, "end": {"line": 6, "character": 0}}, "newText": ""},
            ]},
        ]});
        draft.run(operations(&moving).unwrap(), read).unwrap();
        draft.plan()
    }

    #[test]
    fn a_second_answer_continues_from_the_first() {
        let plan = extract_and_move();
        assert_eq!(plan.files.len(), 2);
        assert_eq!(plan.files[0].kind, FileKind::Created);
        assert!(plan.files[0].after().starts_with("namespace Loja.Errado;"));
        let class = &plan.files[1];
        assert_eq!(class.changes.len(), 1, "{:?}", class.changes);
        assert_eq!(class.changes[0].added, "public class Venda : IVenda\n");
    }

    #[test]
    fn the_picture_of_a_change_has_the_lines_around_it() {
        let text = |lines: Vec<DiffLine>| -> Vec<String> {
            let lines = lines.into_iter().map(|line| match line {
                DiffLine::Same(line) => format!(" {line}"),
                DiffLine::Removed(line) => format!("-{line}"),
                DiffLine::Added(line) => format!("+{line}"),
                DiffLine::Gap => "...".into(),
            });
            lines.collect()
        };
        let edit =
            |line, new: &str| PositionEdit { range: (line, 0)..(line, 1), new_text: new.into() };
        let mut draft = Draft::default();
        let edits = vec![edit(1, "B"), edit(3, "D"), edit(9, "J")];
        let source = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n";
        draft.run(vec![Operation::Edit("/x".into(), edits)], |_| Some(source.into())).unwrap();
        let file = draft.plan().files.remove(0);
        assert_eq!(text(file.diff(Some(1))), [" a", " b", " c", "-d", "+D", " e", " f", " g"]);
        assert_eq!(
            text(file.diff(None)),
            [" a", "-b", "+B", " c", "-d", "+D", " e", " f", " g", " h", " i", "-j", "+J"]
        );
        let far = Operation::Edit("/x".into(), vec![edit(0, "A"), edit(9, "J")]);
        let mut draft = Draft::default();
        draft.run(vec![far], |_| Some(source.into())).unwrap();
        let lines = text(draft.plan().files.remove(0).diff(None));
        assert_eq!(lines[5], "...");
        let created = &extract_and_move().files[0];
        assert!(created.diff(None).iter().all(|line| matches!(line, DiffLine::Added(_))));
    }

    #[test]
    fn unknown_operations_and_missing_files_are_refused() {
        let delete = json!({"documentChanges": [{"kind": "delete", "uri": "file:///l/Venda.cs"}]});
        assert!(matches!(operations(&delete), Err(PlanError::Unsupported(_))));
        let run = |operation| Draft::default().run(vec![operation], read);
        let missing = Operation::Edit("/l/Nada.cs".into(), Vec::new());
        assert!(matches!(run(missing), Err(PlanError::Unreadable(_))));
        assert!(matches!(run(Operation::Create("/l/Uso.cs".into())), Err(PlanError::Exists(_))));
    }

    #[test]
    fn nothing_different_is_an_empty_plan() {
        let same = Operation::Edit("/l/Uso.cs".into(), Vec::new());
        let mut draft = Draft::default();
        draft.run(vec![same], read).unwrap();
        assert!(draft.plan().is_empty());
        assert!(!planned(json!({"changes": {}})).is_wide());
    }

    /// A folder with `A.cs` (CRLF and BOM) and `B.cs`, and a plan that edits both, creates `I.cs`
    /// and moves `C.cs` into a new folder.
    fn on_disk() -> (tempfile::TempDir, EditPlan) {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        fs::write(at("A.cs"), b"\xEF\xBB\xBFum\r\ndois\r\n").unwrap();
        fs::write(at("B.cs"), "um\n").unwrap();
        fs::write(at("C.cs"), "tres\n").unwrap();
        let edit = |text: &str| vec![PositionEdit { range: (0, 0)..(0, 2), new_text: text.into() }];
        let mut draft = Draft::default();
        let operations = vec![
            Operation::Edit(at("A.cs"), edit("1")),
            Operation::Create(at("I.cs")),
            Operation::Edit(
                at("I.cs"),
                vec![PositionEdit { range: (0, 0)..(0, 0), new_text: "novo\nfim\n".into() }],
            ),
            Operation::Rename(at("C.cs"), at("Nova/Pasta/C.cs")),
            Operation::Edit(at("B.cs"), edit("2")),
        ];
        draft.run(operations, |path| Document::open(path).ok().map(|(_, text)| text)).unwrap();
        (dir, draft.plan())
    }

    #[test]
    fn writing_keeps_encoding_and_line_endings() {
        let (dir, plan) = on_disk();
        write(&plan.enabled().files, LineEnding::CrLf).unwrap();
        let read = |name: &str| fs::read(dir.path().join(name)).unwrap();
        assert_eq!(read("A.cs"), b"\xEF\xBB\xBF1\r\ndois\r\n");
        assert_eq!(read("B.cs"), b"2\n");
        assert_eq!(read("I.cs"), b"novo\r\nfim\r\n");
        assert_eq!(read("Nova/Pasta/C.cs"), b"tres\n");
        assert!(!dir.path().join("C.cs").exists());
    }

    #[test]
    fn a_failure_puts_everything_back() {
        let (dir, mut plan) = on_disk();
        // The last one to be written changed after the preview.
        let last = plan.files.iter().position(|file| file.path.ends_with("B.cs")).unwrap();
        let file = plan.files.remove(last);
        plan.files.push(file);
        fs::write(dir.path().join("B.cs"), "outro\n").unwrap();
        let error = write(&plan.files, LineEnding::Lf).unwrap_err();
        assert!(matches!(error, PlanError::Changed(_)), "{error}");
        let mut names: Vec<_> =
            fs::read_dir(dir.path()).unwrap().map(|it| it.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["A.cs", "B.cs", "C.cs"]);
        assert_eq!(fs::read(dir.path().join("A.cs")).unwrap(), b"\xEF\xBB\xBFum\r\ndois\r\n");
    }
}

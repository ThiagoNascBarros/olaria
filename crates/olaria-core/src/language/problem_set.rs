//! What the error list shows (OLARIA-045): the errors of the last build and those of the C#
//! server together, each one once, and only those of the chosen files.

use std::{
    cmp::Ordering,
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::problem::{Problem, Severity};

/// Which files count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Solution,
    OpenDocuments,
    CurrentProject,
    CurrentDocument,
    /// Those Git says are not committed.
    ChangedDocuments,
}

impl Scope {
    pub const ALL: [Self; 5] = [
        Self::Solution,
        Self::OpenDocuments,
        Self::CurrentProject,
        Self::CurrentDocument,
        Self::ChangedDocuments,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Solution => "Solução inteira",
            Self::OpenDocuments => "Documentos abertos",
            Self::CurrentProject => "Projeto atual",
            Self::CurrentDocument => "Documento atual",
            Self::ChangedDocuments => "Documentos alterados",
        }
    }
}

/// Whose problems count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Origin {
    #[default]
    Both,
    Build,
    Live,
}

impl Origin {
    pub const ALL: [Self; 3] = [Self::Both, Self::Build, Self::Live];

    pub fn label(self) -> &'static str {
        match self {
            Self::Both => "Build + IntelliSense",
            Self::Build => "Somente build",
            Self::Live => "Somente IntelliSense",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Severity,
    Code,
    Message,
    Project,
    File,
    Line,
}

/// The files the scopes are about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
    pub current: Option<PathBuf>,
    pub open: Vec<PathBuf>,
    /// Name of the project of the current file.
    pub project: Option<String>,
    pub changed: HashSet<PathBuf>,
}

/// What the user chose to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub scope: Scope,
    pub origin: Origin,
    pub search: String,
    pub hidden: Vec<Severity>,
    pub sort: Column,
    pub descending: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            scope: Scope::default(),
            origin: Origin::default(),
            search: String::new(),
            hidden: Vec::new(),
            sort: Column::Severity,
            descending: false,
        }
    }
}

impl View {
    /// A click on a header: orders by it, and the other way around the second time.
    pub fn sort_by(&mut self, column: Column) {
        self.descending = self.sort == column && !self.descending;
        self.sort = column;
    }
}

/// What the server knows, to tell which errors of the build are out of date.
pub struct Known<'a> {
    /// Whether the server says everything about the file as it is now.
    pub follows: &'a dyn Fn(&Path) -> bool,
    /// Files edited since the build.
    pub edited: &'a HashSet<PathBuf>,
    /// Codes that only a build finds.
    pub build_only: &'a HashSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProblemSet {
    build: Vec<Problem>,
    live: Vec<Problem>,
    both: Vec<Problem>,
}

/// The rows, and how many of each severity there are, also of the hidden ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub rows: Vec<Problem>,
    pub errors: usize,
    pub warnings: usize,
    pub messages: usize,
}

impl ProblemSet {
    pub fn new(build: Vec<Problem>, live: Vec<Problem>, known: &Known) -> Self {
        let (build, live) = (once(build), once(live));
        // For a file the server follows, it knows better: what it does not say was fixed, unless
        // only a build finds it. The text of each may be in another language, so the message does
        // not count.
        let place = |problem: &Problem| (problem.code.clone(), problem.position.0);
        let live_places: HashSet<_> =
            live.iter().map(|problem| (problem.path.clone(), place(problem))).collect();
        let current = build.iter().filter(|problem| {
            let path = &problem.path;
            if !(known.follows)(path) {
                return !live_places.contains(&(path.clone(), place(problem)));
            }
            // "ENC" is about what a running program cannot receive.
            let is_build_only =
                known.build_only.contains(&problem.code) || problem.code.starts_with("ENC");
            is_build_only && !known.edited.contains(path)
        });
        let both = once(current.chain(&live).cloned().collect());
        Self { build, live, both }
    }

    pub fn of(&self, origin: Origin) -> &[Problem] {
        match origin {
            Origin::Both => &self.both,
            Origin::Build => &self.build,
            Origin::Live => &self.live,
        }
    }

    pub fn show(&self, view: &View, files: &Files) -> Shown {
        let search = view.search.trim().to_lowercase();
        let in_scope = |problem: &Problem| {
            let path = &problem.path;
            match view.scope {
                Scope::Solution => true,
                Scope::OpenDocuments => files.open.contains(path),
                Scope::CurrentDocument => files.current.as_ref() == Some(path),
                Scope::ChangedDocuments => files.changed.contains(path),
                Scope::CurrentProject => {
                    files.project.is_some() && files.project == problem.project
                }
            }
        };
        let matches = |problem: &Problem| {
            let file = problem.path.file_name().unwrap_or_default().to_string_lossy();
            search.is_empty()
                || [problem.message.as_str(), &problem.code, &file]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&search))
        };
        let found: Vec<_> =
            self.of(view.origin).iter().filter(|it| in_scope(it) && matches(it)).collect();
        let count = |severity| found.iter().filter(|it| it.severity == severity).count();
        let (errors, warnings, messages) =
            (count(Severity::Error), count(Severity::Warning), count(Severity::Info));
        let visible = found.into_iter().filter(|it| !view.hidden.contains(&it.severity));
        let mut rows: Vec<_> = visible.cloned().collect();
        rows.sort_by(|a, b| {
            let by = compare(a, b, view.sort);
            // Ties keep the order of the files, whichever way the column goes.
            if view.descending { by.reverse() } else { by }.then_with(|| place_order(a, b))
        });
        Shown { rows, errors, warnings, messages }
    }
}

fn compare(a: &Problem, b: &Problem, column: Column) -> Ordering {
    match column {
        Column::Severity => a.severity.cmp(&b.severity),
        Column::Code => a.code.cmp(&b.code),
        Column::Message => a.message.to_lowercase().cmp(&b.message.to_lowercase()),
        Column::Project => a.project.cmp(&b.project),
        Column::File => a.path.file_name().cmp(&b.path.file_name()),
        Column::Line => a.position.0.cmp(&b.position.0),
    }
}

fn place_order(a: &Problem, b: &Problem) -> Ordering {
    (a.severity, &a.path, a.position, &a.code).cmp(&(b.severity, &b.path, b.position, &b.code))
}

/// Without repeated ones, such as those of a file that is in two projects.
fn once(mut problems: Vec<Problem>) -> Vec<Problem> {
    let mut seen = HashSet::new();
    problems.retain(|it| {
        seen.insert((it.path.clone(), it.position, it.code.clone(), it.message.clone()))
    });
    problems
}

#[cfg(test)]
mod tests {
    use super::{super::problem::Source, *};

    fn problem(source: Source, code: &str, path: &str, line: u32) -> Problem {
        Problem {
            severity: match code.starts_with("IDE") {
                true => Severity::Info,
                false if code.ends_with('3') => Severity::Error,
                false => Severity::Warning,
            },
            code: code.to_owned(),
            message: format!("{code} em {source:?}"),
            path: path.into(),
            position: (line, 4),
            end: (line, 8),
            source,
            project: Some(path.split('/').nth(1).unwrap_or_default().to_owned()),
            help: None,
        }
    }

    fn build(code: &str, path: &str, line: u32) -> Problem {
        problem(Source::Build, code, path, line)
    }

    fn live(code: &str, path: &str, line: u32) -> Problem {
        problem(Source::Live, code, path, line)
    }

    /// The server follows `/Loja/Aberto.cs` and nothing else.
    fn set(build: Vec<Problem>, live: Vec<Problem>, edited: &[&str]) -> ProblemSet {
        let edited = edited.iter().map(PathBuf::from).collect();
        let build_only = HashSet::from(["CS0169".to_owned()]);
        let follows = |path: &Path| path.ends_with("Aberto.cs");
        ProblemSet::new(
            build,
            live,
            &Known { follows: &follows, edited: &edited, build_only: &build_only },
        )
    }

    fn codes(shown: &Shown) -> Vec<&str> {
        shown.rows.iter().map(|problem| problem.code.as_str()).collect()
    }

    fn show(set: &ProblemSet, origin: Origin) -> Shown {
        set.show(&View { origin, ..View::default() }, &Files::default())
    }

    #[test]
    fn the_same_error_from_both_shows_once() {
        let set = set(
            vec![build("CS0103", "/Loja/Aberto.cs", 3), build("CS0219", "/Loja/Fechado.cs", 7)],
            vec![live("CS0103", "/Loja/Aberto.cs", 3), live("CS0219", "/Loja/Fechado.cs", 7)],
            &[],
        );
        let both = show(&set, Origin::Both);
        assert_eq!(codes(&both), ["CS0103", "CS0219"]);
        assert!(both.rows.iter().all(|problem| problem.source == Source::Live));
        assert_eq!(show(&set, Origin::Build).rows.len(), 2);
        assert_eq!(show(&set, Origin::Live).rows.len(), 2);
    }

    #[test]
    fn two_errors_of_one_source_on_a_line_are_two() {
        let mut other = live("CS0103", "/Loja/Aberto.cs", 3);
        other.message = "outro nome".to_owned();
        let set =
            set(vec![], vec![live("CS0103", "/Loja/Aberto.cs", 3), other.clone(), other], &[]);
        assert_eq!(show(&set, Origin::Both).errors, 2);
    }

    #[test]
    fn what_the_server_no_longer_says_was_fixed() {
        let fixed = vec![build("CS0103", "/Loja/Aberto.cs", 3)];
        assert!(show(&set(fixed.clone(), vec![], &[]), Origin::Both).rows.is_empty());
        assert_eq!(show(&set(fixed, vec![], &[]), Origin::Build).errors, 1);
        // It does not follow this one.
        let closed = vec![build("CS0103", "/Loja/Fechado.cs", 3)];
        assert_eq!(show(&set(closed, vec![], &[]), Origin::Both).errors, 1);
    }

    #[test]
    fn what_only_a_build_finds_stays_until_the_file_is_edited() {
        let unused = vec![build("CS0169", "/Loja/Aberto.cs", 5)];
        assert_eq!(show(&set(unused.clone(), vec![], &[]), Origin::Both).warnings, 1);
        let edited = set(unused, vec![], &["/Loja/Aberto.cs"]);
        assert!(show(&edited, Origin::Both).rows.is_empty());
    }

    #[test]
    fn each_scope_has_its_files_and_the_counts_follow() {
        let set = set(
            vec![build("CS0103", "/Outro/Fechado.cs", 1)],
            vec![live("CS0219", "/Loja/Aberto.cs", 1), live("IDE0044", "/Loja/Venda.cs", 1)],
            &[],
        );
        let files = Files {
            current: Some("/Loja/Venda.cs".into()),
            open: vec!["/Loja/Aberto.cs".into(), "/Loja/Venda.cs".into()],
            project: Some("Loja".to_owned()),
            changed: HashSet::from(["/Outro/Fechado.cs".into()]),
        };
        let show = |scope| {
            let shown = set.show(&View { scope, ..View::default() }, &files);
            (shown.errors, shown.warnings, shown.messages)
        };
        assert_eq!(show(Scope::Solution), (1, 1, 1));
        assert_eq!(show(Scope::OpenDocuments), (0, 1, 1));
        assert_eq!(show(Scope::CurrentProject), (0, 1, 1));
        assert_eq!(show(Scope::CurrentDocument), (0, 0, 1));
        assert_eq!(show(Scope::ChangedDocuments), (1, 0, 0));
        let nothing = View { scope: Scope::CurrentProject, ..View::default() };
        assert!(set.show(&nothing, &Files::default()).rows.is_empty());
    }

    #[test]
    fn searches_the_description_the_code_and_the_file() {
        let set = set(
            vec![],
            vec![live("CS0219", "/Loja/Aberto.cs", 1), live("IDE0044", "/Loja/Venda.cs", 1)],
            &[],
        );
        let search = |text: &str| {
            let view = View { search: text.to_owned(), ..View::default() };
            codes(&set.show(&view, &Files::default())).join(",")
        };
        assert_eq!(search("cs0219"), "CS0219");
        assert_eq!(search(" venda "), "IDE0044");
        assert_eq!(search("IDE0044 em"), "IDE0044");
        // The folder is in every row, so it would find everything.
        assert_eq!(search("loja"), "");
    }

    #[test]
    fn a_hidden_severity_still_counts() {
        let set = set(vec![], vec![live("CS0219", "/Loja/Aberto.cs", 1)], &[]);
        let view = View { hidden: vec![Severity::Warning], ..View::default() };
        let shown = set.show(&view, &Files::default());
        assert_eq!((shown.rows.len(), shown.warnings), (0, 1));
    }

    #[test]
    fn a_header_orders_and_then_turns_around() {
        let set = set(
            vec![],
            vec![
                live("CS0219", "/Loja/B.cs", 9),
                live("CS0103", "/Loja/C.cs", 2),
                live("IDE0044", "/Loja/A.cs", 5),
            ],
            &[],
        );
        let mut view = View::default();
        let mut order = |column| {
            view.sort_by(column);
            codes(&set.show(&view, &Files::default())).join(",")
        };
        assert_eq!(order(Column::File), "IDE0044,CS0219,CS0103");
        assert_eq!(order(Column::File), "CS0103,CS0219,IDE0044");
        assert_eq!(order(Column::Line), "CS0103,IDE0044,CS0219");
        assert_eq!(order(Column::Code), "CS0103,CS0219,IDE0044");
        assert_eq!(order(Column::Severity), "CS0103,CS0219,IDE0044");
    }
}

//! Code coverage of the tests: the Cobertura report that `dotnet test --collect "XPlat Code
//! Coverage"` writes (coverlet), read into lines per file and a tree of modules, classes and
//! methods, as Visual Studio's "Resultados da Cobertura de Código".

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// What `dotnet test` needs to collect coverage, as Visual Studio does on Linux.
pub const COLLECT: [&str; 2] = ["--collect", "XPlat Code Coverage"];

/// Name of the report file coverlet writes, in a folder of its own for each project.
pub const REPORT: &str = "coverage.cobertura.xml";

/// How much of a line ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LineState {
    NotCovered,
    /// It ran, but not every branch of it.
    Partial,
    Covered,
}

/// A line with code, 1-based as in the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineCoverage {
    pub line: u32,
    pub state: LineState,
}

/// Lines covered and not covered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub covered: usize,
    pub not_covered: usize,
}

impl Counts {
    fn of(lines: &[LineCoverage]) -> Self {
        let covered = lines.iter().filter(|line| line.state != LineState::NotCovered).count();
        Self { covered, not_covered: lines.len() - covered }
    }

    fn add(&mut self, other: Self) {
        self.covered += other.covered;
        self.not_covered += other.not_covered;
    }

    /// Covered share, from 0 to 100.
    pub fn percent(&self) -> f64 {
        match self.covered + self.not_covered {
            0 => 0.,
            total => self.covered as f64 * 100. / total as f64,
        }
    }

    /// `87,50%`, as Visual Studio shows it in Portuguese.
    pub fn percent_label(&self) -> String {
        format!("{:.2}%", self.percent()).replace('.', ",")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MethodCoverage {
    pub name: String,
    pub file: PathBuf,
    /// First line with code, 1-based.
    pub line: u32,
    pub counts: Counts,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassCoverage {
    pub name: String,
    pub counts: Counts,
    pub methods: Vec<MethodCoverage>,
}

/// An assembly: a project of the solution.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleCoverage {
    pub name: String,
    pub counts: Counts,
    pub classes: Vec<ClassCoverage>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Coverage {
    /// Lines of each file, sorted.
    pub files: BTreeMap<PathBuf, Vec<LineCoverage>>,
    pub modules: Vec<ModuleCoverage>,
}

impl Coverage {
    pub fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        self.modules.iter().for_each(|module| counts.add(module.counts));
        counts
    }

    /// Joins the report of another test project. A line covered in either counts as covered.
    pub fn merge(&mut self, other: Coverage) {
        for (file, lines) in other.files {
            let mine = self.files.entry(file).or_default();
            for line in lines {
                match mine.iter_mut().find(|it| it.line == line.line) {
                    Some(found) => found.state = found.state.max(line.state),
                    None => mine.push(line),
                }
            }
            mine.sort_by_key(|line| line.line);
        }
        for module in other.modules {
            match self.modules.iter_mut().find(|it| it.name == module.name) {
                // The same assembly tested by two projects: keep the best of each class.
                Some(found) => {
                    for class in module.classes {
                        match found.classes.iter_mut().find(|it| it.name == class.name) {
                            Some(mine) if mine.counts.covered >= class.counts.covered => {}
                            Some(mine) => *mine = class,
                            None => found.classes.push(class),
                        }
                    }
                    found.counts = Counts::default();
                    let counts = found.classes.iter().map(|class| class.counts);
                    counts.for_each(|counts| found.counts.add(counts));
                }
                None => self.modules.push(module),
            }
        }
        self.modules.sort_by(|a, b| a.name.cmp(&b.name));
    }
}

fn line_of(node: roxmltree::Node) -> Option<LineCoverage> {
    let line = node.attribute("number")?.parse().ok()?;
    let hits: u64 = node.attribute("hits")?.parse().ok()?;
    // "50% (1/2)": not every branch ran.
    let partial = node
        .attribute("condition-coverage")
        .and_then(|text| text.split_once('(')?.1.strip_suffix(')')?.split_once('/'))
        .is_some_and(|(done, total)| done != total);
    let state = match (hits, partial) {
        (0, _) => LineState::NotCovered,
        (_, true) => LineState::Partial,
        _ => LineState::Covered,
    };
    Some(LineCoverage { line, state })
}

fn lines_under(node: roxmltree::Node) -> Vec<LineCoverage> {
    let lines = node.children().find(|child| child.has_tag_name("lines"));
    let lines = lines.into_iter().flat_map(|lines| lines.children());
    lines.filter(|line| line.has_tag_name("line")).filter_map(line_of).collect()
}

/// Reads a Cobertura report. Relative file names are resolved against its `<source>`.
pub fn read_cobertura(xml: &str) -> Result<Coverage, roxmltree::Error> {
    let document = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}'))?;
    let source = document
        .descendants()
        .find(|node| node.has_tag_name("source"))
        .and_then(|node| node.text())
        .map(|text| PathBuf::from(text.trim()))
        .unwrap_or_default();
    let mut coverage = Coverage::default();
    for package in document.descendants().filter(|node| node.has_tag_name("package")) {
        let mut module = ModuleCoverage {
            name: package.attribute("name").unwrap_or_default().to_owned(),
            counts: Counts::default(),
            classes: Vec::new(),
        };
        let mut classes: BTreeMap<String, ClassCoverage> = BTreeMap::new();
        for class in package.descendants().filter(|node| node.has_tag_name("class")) {
            let file = source.join(Path::new(class.attribute("filename").unwrap_or_default()));
            let lines = lines_under(class);
            let entry = coverage.files.entry(file.clone()).or_default();
            entry.extend(lines.iter().copied());
            // coverlet writes compiler-generated classes (async, lambdas) apart: `A/<B>d__1`.
            let name = class.attribute("name").unwrap_or_default();
            let name = name.split('/').next().unwrap_or(name).to_owned();
            let item = classes.entry(name.clone()).or_insert_with(|| ClassCoverage {
                name,
                counts: Counts::default(),
                methods: Vec::new(),
            });
            item.counts.add(Counts::of(&lines));
            let methods = class.descendants().filter(|node| node.has_tag_name("method"));
            for method in methods {
                let lines = lines_under(method);
                let Some(first) = lines.first() else { continue };
                item.methods.push(MethodCoverage {
                    name: method.attribute("name").unwrap_or_default().to_owned(),
                    file: file.clone(),
                    line: first.line,
                    counts: Counts::of(&lines),
                });
            }
        }
        for class in classes.into_values() {
            module.counts.add(class.counts);
            module.classes.push(class);
        }
        coverage.modules.push(module);
    }
    for lines in coverage.files.values_mut() {
        lines.sort_by_key(|line| line.line);
        lines.dedup_by(|a, b| {
            let same = a.line == b.line;
            if same {
                b.state = b.state.max(a.state);
            }
            same
        });
    }
    coverage.modules.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(coverage)
}

/// The reports coverlet left under `folder`, one per test project.
pub fn find_reports(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.file_name().is_some_and(|name| name == REPORT) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<coverage line-rate="0.75" version="1.9">
  <sources><source>/src/Loja/</source></sources>
  <packages>
    <package name="Loja">
      <classes>
        <class name="Loja.Pedido" filename="Pedido.cs" line-rate="0.75">
          <methods>
            <method name="Total" signature="()">
              <lines>
                <line number="5" hits="3" branch="False" />
                <line number="6" hits="3" branch="True" condition-coverage="50% (1/2)" />
                <line number="7" hits="0" branch="False" />
              </lines>
            </method>
            <method name="Vazio" signature="()"><lines /></method>
          </methods>
          <lines>
            <line number="5" hits="3" branch="False" />
            <line number="6" hits="3" branch="True" condition-coverage="50% (1/2)" />
            <line number="7" hits="0" branch="False" />
          </lines>
        </class>
        <class name="Loja.Pedido/&lt;Salvar&gt;d__2" filename="Pedido.cs" line-rate="1">
          <methods />
          <lines><line number="12" hits="1" branch="False" /></lines>
        </class>
      </classes>
    </package>
  </packages>
</coverage>"#;

    #[test]
    fn reads_lines_classes_and_methods() {
        let coverage = read_cobertura(REPORT_XML).unwrap();
        let lines = &coverage.files[Path::new("/src/Loja/Pedido.cs")];
        let states: Vec<_> = lines.iter().map(|line| (line.line, line.state)).collect();
        assert_eq!(
            states,
            [
                (5, LineState::Covered),
                (6, LineState::Partial),
                (7, LineState::NotCovered),
                (12, LineState::Covered)
            ]
        );
        let module = &coverage.modules[0];
        assert_eq!(module.name, "Loja");
        // The generated class of the async method joins its class.
        assert_eq!(module.classes.len(), 1);
        assert_eq!(module.classes[0].counts, Counts { covered: 3, not_covered: 1 });
        assert_eq!(module.classes[0].methods.len(), 1);
        assert_eq!(module.classes[0].methods[0].line, 5);
        assert_eq!(coverage.counts().percent_label(), "75,00%");
    }

    #[test]
    fn merging_keeps_a_line_covered_by_either_project() {
        let mut first = read_cobertura(REPORT_XML).unwrap();
        let second =
            read_cobertura(&REPORT_XML.replace(r#"number="7" hits="0""#, r#"number="7" hits="2""#))
                .unwrap();
        first.merge(second);
        let lines = &first.files[Path::new("/src/Loja/Pedido.cs")];
        assert!(lines.iter().all(|line| line.state != LineState::NotCovered));
        assert_eq!(first.modules.len(), 1);
        assert_eq!(first.counts(), Counts { covered: 4, not_covered: 0 });
        assert!(read_cobertura("<x").is_err());
    }

    #[test]
    fn finds_the_reports_in_their_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a1/b")).unwrap();
        std::fs::write(dir.path().join("a1/b").join(REPORT), "").unwrap();
        std::fs::write(dir.path().join("x.trx"), "").unwrap();
        assert_eq!(find_reports(dir.path()), [dir.path().join("a1/b").join(REPORT)]);
    }
}

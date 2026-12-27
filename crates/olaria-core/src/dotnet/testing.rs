//! User tests: where they are, how to choose which to run and what happened to each one.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

use ignore::WalkBuilder;
use regex::Regex;
use tree_sitter::{Node, Parser};

use crate::dotnet::{msbuild::project_traits, solution::Solution};

/// Attributes that mark a test in xUnit, NUnit and MSTest.
const ATTRIBUTES: [&str; 8] = [
    "Fact",
    "Theory",
    "Test",
    "TestCase",
    "TestCaseSource",
    "TestMethod",
    "DataTestMethod",
    "SkippableFact",
];

/// Identifies a test method the way the `dotnet test` report does.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TestId {
    /// Two projects may have classes with the same name.
    pub project: PathBuf,
    /// Full name, with `+` before a nested class.
    pub class: String,
    pub method: String,
}

impl TestId {
    /// Class without the namespace.
    pub fn class_name(&self) -> &str {
        self.class.rsplit('.').next().unwrap_or(&self.class)
    }
}

/// A trait of a test, as Visual Studio groups them: xUnit's `[Trait("Name", "Value")]`, NUnit's
/// `[Category("Value")]` and MSTest's `[TestCategory("Value")]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TestTrait {
    pub name: String,
    pub value: String,
}

impl TestTrait {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { name: name.into(), value: value.into() }
    }

    /// `Categoria [Lenta]`, as the Test Explorer shows it.
    pub fn label(&self) -> String {
        format!("{} [{}]", self.name, self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestMethod {
    pub id: TestId,
    pub file: PathBuf,
    /// Line of the method name, 0-based.
    pub line: usize,
    /// The method's traits and those of its classes.
    pub traits: Vec<TestTrait>,
}

/// Finds tests in the source code. It does not compile, so it works even with a broken project.
///
/// shortcut: sees only known attributes; user-defined ones derived from them would require
/// loading the compiled program.
pub fn discover(solution: &Solution) -> Vec<TestMethod> {
    let projects = solution.projects().into_iter();
    let projects =
        projects.filter(|project| project.exists && project_traits(&project.file).is_test);
    let mut tests = Vec::new();
    for project in projects {
        let skip = |name: &std::ffi::OsStr| name == "bin" || name == "obj";
        let files = WalkBuilder::new(project.dir())
            .filter_entry(move |entry| !skip(entry.file_name()))
            .build()
            .flatten()
            .map(ignore::DirEntry::into_path)
            .filter(|path| path.extension().is_some_and(|extension| extension == "cs"));
        for file in files {
            // The compiler accepts other encodings, and test names rarely have accents.
            let Ok(source) = fs::read(&file) else { continue };
            let source = String::from_utf8_lossy(&source);
            tests.extend(scan(&source, &project.file).into_iter().map(|found| TestMethod {
                id: found.id,
                file: file.clone(),
                line: found.line,
                traits: found.traits,
            }));
        }
    }
    tests.sort_by(|a, b| {
        (&a.id.project, &a.id.class, a.line).cmp(&(&b.id.project, &b.id.class, b.line))
    });
    tests
}

/// Tests of a file, with the line of each one.
pub fn find_tests(source: &str, project: &Path) -> Vec<(TestId, usize)> {
    scan(source, project).into_iter().map(|found| (found.id, found.line)).collect()
}

/// A test found in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundTest {
    pub id: TestId,
    pub line: usize,
    pub traits: Vec<TestTrait>,
}

/// Tests of a file, with their line and traits.
pub fn scan(source: &str, project: &Path) -> Vec<FoundTest> {
    let mut parser = Parser::new();
    if parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else { return Vec::new() };
    let mut tests = Vec::new();
    visit(tree.root_node(), source, "", &[], &mut tests);
    let with_project = |(class, method, line, traits)| FoundTest {
        id: TestId { project: project.to_path_buf(), class, method },
        line,
        traits,
    };
    tests.into_iter().map(with_project).collect()
}

type Scanned = (String, String, usize, Vec<TestTrait>);

fn visit(node: Node, source: &str, scope: &str, inherited: &[TestTrait], tests: &mut Vec<Scanned>) {
    let mut scope = scope.to_owned();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let name = || child.child_by_field_name("name").map(|name| &source[name.byte_range()]);
        match child.kind() {
            "namespace_declaration" => {
                let inner = join(&scope, '.', name().unwrap_or_default());
                visit(child, source, &inner, inherited, tests);
            }
            "file_scoped_namespace_declaration" => {
                // Applies to the rest of the file, which may come inside or next to it in the tree.
                scope = name().unwrap_or_default().to_owned();
                visit(child, source, &scope, inherited, tests);
            }
            "class_declaration" | "record_declaration" | "struct_declaration" => {
                let nested = matches!(node.kind(), "declaration_list")
                    && node.parent().is_some_and(|parent| parent.kind() != "namespace_declaration");
                let inner =
                    join(&scope, if nested { '+' } else { '.' }, name().unwrap_or_default());
                let mut traits = inherited.to_vec();
                traits.extend(traits_of(child, source));
                visit(child, source, &inner, &traits, tests);
            }
            "method_declaration" if is_test(child, source) => {
                if let Some(name) = child.child_by_field_name("name") {
                    let method = source[name.byte_range()].to_owned();
                    let mut traits = inherited.to_vec();
                    traits.extend(traits_of(child, source));
                    traits.sort();
                    traits.dedup();
                    tests.push((scope.clone(), method, name.start_position().row, traits));
                }
            }
            "declaration_list" => visit(child, source, &scope, inherited, tests),
            _ => {}
        }
    }
}

fn join(scope: &str, separator: char, name: &str) -> String {
    if scope.is_empty() { name.to_owned() } else { format!("{scope}{separator}{name}") }
}

fn is_test(method: Node, source: &str) -> bool {
    let mut lists = method.walk();
    method.named_children(&mut lists).filter(|list| list.kind() == "attribute_list").any(|list| {
        let mut attributes = list.walk();
        list.named_children(&mut attributes)
            .filter_map(|attribute| attribute.child_by_field_name("name"))
            .any(|name| {
                let name = source[name.byte_range()].rsplit('.').next().unwrap_or_default();
                ATTRIBUTES.contains(&name.strip_suffix("Attribute").unwrap_or(name))
            })
    })
}

/// Attributes of a declaration, by their name without `Attribute`, with their string arguments.
fn attributes<'a>(node: Node<'a>, source: &'a str) -> Vec<(&'a str, Vec<String>)> {
    let mut found = Vec::new();
    let mut lists = node.walk();
    for list in node.named_children(&mut lists).filter(|list| list.kind() == "attribute_list") {
        let mut items = list.walk();
        for attribute in list.named_children(&mut items) {
            let Some(name) = attribute.child_by_field_name("name") else { continue };
            let name = source[name.byte_range()].rsplit('.').next().unwrap_or_default();
            let name = name.strip_suffix("Attribute").unwrap_or(name);
            let mut strings = Vec::new();
            let mut arguments = attribute.walk();
            for list in attribute.named_children(&mut arguments) {
                if list.kind() != "attribute_argument_list" {
                    continue;
                }
                let mut each = list.walk();
                for argument in list.named_children(&mut each) {
                    let text = source[argument.byte_range()].trim();
                    if let Some(text) = text.strip_prefix('"').and_then(|it| it.strip_suffix('"')) {
                        strings.push(text.to_owned());
                    }
                }
            }
            found.push((name, strings));
        }
    }
    found
}

fn traits_of(node: Node, source: &str) -> Vec<TestTrait> {
    attributes(node, source)
        .into_iter()
        .filter_map(|(name, arguments)| match (name, arguments.as_slice()) {
            ("Trait", [name, value]) => Some(TestTrait::new(name, value)),
            ("Category" | "TestCategory", [value]) => Some(TestTrait::new(name, value)),
            _ => None,
        })
        .collect()
}

/// Expression for `dotnet test --filter` to run only these tests, with all their cases.
pub fn filter<'a>(tests: impl IntoIterator<Item = &'a TestId>) -> String {
    let one = |id: &TestId| {
        let name = format!("{}.{}", id.class, id.method);
        // NUnit includes the arguments in the name of each case.
        format!("FullyQualifiedName={name}|FullyQualifiedName~{name}\\(")
    };
    tests.into_iter().map(one).collect::<Vec<_>>().join("|")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Failed,
    Skipped,
    Passed,
}

/// Result of a case. A method with several data rows has one case for each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub id: TestId,
    /// Case name, with the arguments.
    pub name: String,
    pub outcome: Outcome,
    pub duration: Duration,
    pub message: String,
    pub stack: String,
    /// What the test wrote to the standard output.
    pub output: String,
}

/// Reads a project's TRX report.
pub fn read_results(trx: &str, project: &Path) -> Result<Vec<TestResult>, roxmltree::Error> {
    let document = roxmltree::Document::parse(trx.trim_start_matches('\u{feff}'))?;
    let tests: HashMap<_, _> = document
        .descendants()
        .filter(|node| node.has_tag_name("UnitTest"))
        .filter_map(|test| {
            let method = test.children().find(|node| node.has_tag_name("TestMethod"))?;
            // MSTest may append the assembly after a comma.
            let class = method.attribute("className")?.split(',').next()?.trim().to_owned();
            let name = method.attribute("name")?.split('(').next()?;
            let name = name.strip_prefix(&format!("{class}.")).unwrap_or(name).to_owned();
            Some((
                test.attribute("id")?,
                TestId { project: project.to_path_buf(), class, method: name },
            ))
        })
        .collect();
    let results = document.descendants().filter(|node| node.has_tag_name("UnitTestResult"));
    Ok(results
        .filter_map(|result| {
            let id = tests.get(result.attribute("testId")?)?.clone();
            let text = |tag: &str| {
                let node = result.descendants().find(|node| node.has_tag_name(tag));
                node.and_then(|node| node.text()).unwrap_or_default().to_owned()
            };
            Some(TestResult {
                name: result.attribute("testName").unwrap_or(&id.method).to_owned(),
                outcome: match result.attribute("outcome") {
                    Some("Passed") => Outcome::Passed,
                    Some("NotExecuted" | "Inconclusive") => Outcome::Skipped,
                    _ => Outcome::Failed,
                },
                duration: result.attribute("duration").and_then(parse_duration).unwrap_or_default(),
                message: text("Message"),
                stack: text("StackTrace"),
                output: text("StdOut"),
                id,
            })
        })
        .collect())
}

/// `00:00:01.5` in hours, minutes and seconds.
fn parse_duration(text: &str) -> Option<Duration> {
    let mut parts = text.split(':');
    let hours: f64 = parts.next()?.parse().ok()?;
    let minutes: f64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    Duration::try_from_secs_f64(hours * 3600. + minutes * 60. + seconds).ok()
}

static FRAME: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?m) (/[^\n]+?):\D{1,12}(\d+)\s*$").ok());

/// First location of the code mentioned in a stack trace, with a 0-based line.
pub fn stack_location(stack: &str) -> Option<(PathBuf, u32)> {
    let found = FRAME.as_ref()?.captures(stack)?;
    let line = found[2].parse::<u32>().ok()?.checked_sub(1)?;
    Some((Path::new(&found[1]).to_path_buf(), line))
}

/// A line of a stack trace, with the place in the code when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFrame {
    pub text: String,
    pub place: Option<(PathBuf, u32)>,
}

/// Each line of a stack trace, so that the ones with a place can be opened.
pub fn stack_frames(stack: &str) -> Vec<StackFrame> {
    stack
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| StackFrame {
            text: line.to_owned(),
            place: stack_location(&format!(" {line}")),
        })
        .collect()
}

static HOST: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[^:,]+: (\d+), [^:,]+: \S+$").ok());

/// ID of the process waiting for the debugger, when this output line announces it.
///
/// The surrounding text is localized, so only the format counts.
pub fn debug_host(line: &str) -> Option<i64> {
    HOST.as_ref()?.captures(line.trim())?[1].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
using Xunit;
namespace Loja.Testes;

public class PedidoTestes
{
    [Fact]
    public void Soma() { }

    [Theory, Trait("a", "b")]
    [InlineData(1)]
    public async Task Desconto(int valor) { await Task.Yield(); }

    public void Ajuda() { }

    public class Frete
    {
        [NUnit.Framework.TestAttribute]
        public void Gratis() { }
    }
}
"#;

    #[test]
    fn finds_tests_with_class_namespace_and_line() {
        let tests = find_tests(SOURCE, Path::new("a"));
        let names: Vec<_> =
            tests.iter().map(|(id, line)| (format!("{}.{}", id.class, id.method), *line)).collect();
        assert_eq!(
            names,
            [
                ("Loja.Testes.PedidoTestes.Soma".to_owned(), 7),
                ("Loja.Testes.PedidoTestes.Desconto".to_owned(), 11),
                ("Loja.Testes.PedidoTestes+Frete.Gratis".to_owned(), 18),
            ]
        );
    }

    #[test]
    fn block_namespaces_and_broken_code_still_work() {
        let source =
            "namespace A.B { class T { [TestMethod] void X() { var a = 1 } } class U { } }";
        assert_eq!(find_tests(source, Path::new("a"))[0].0.class, "A.B.T");
        assert!(find_tests("class { [Fact", Path::new("a")).is_empty());
        assert!(find_tests("", Path::new("a")).is_empty());
    }

    #[test]
    fn report_brings_outcome_message_and_place() {
        let trx = r#"<?xml version="1.0"?>
<TestRun xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010"><Results>
<UnitTestResult testId="1" testName="N.T.X(a: 1)" duration="00:00:01.5000000" outcome="Failed">
<Output><StdOut>Pedido 7</StdOut><ErrorInfo><Message>Esperado: 1</Message><StackTrace>   at System.X()
   at N.T.X() in /tmp/a b/T.cs:line 18</StackTrace></ErrorInfo></Output></UnitTestResult>
<UnitTestResult testId="2" testName="Y" duration="00:00:00" outcome="NotExecuted" /></Results>
<TestDefinitions><UnitTest id="1"><TestMethod className="N.T" name="X" /></UnitTest>
<UnitTest id="2"><TestMethod className="N.T, Lib" name="Y(2)" /></UnitTest></TestDefinitions></TestRun>"#;
        let results = read_results(trx, Path::new("a")).unwrap();
        assert_eq!(results[0].outcome, Outcome::Failed);
        assert_eq!(results[0].duration, Duration::from_millis(1500));
        assert_eq!(results[0].message, "Esperado: 1");
        assert_eq!(results[0].output, "Pedido 7");
        assert_eq!(stack_location(&results[0].stack), Some(("/tmp/a b/T.cs".into(), 17)));
        assert_eq!(
            results[1].id,
            TestId { project: "a".into(), class: "N.T".into(), method: "Y".into() }
        );
        assert_eq!(results[1].outcome, Outcome::Skipped);
        assert!(read_results("<x", Path::new("a")).is_err());
    }

    #[test]
    fn traits_come_from_the_method_and_its_classes() {
        let source = r#"
namespace N;
[Trait("Area", "Loja")]
public class T
{
    [Fact, Trait("Velocidade", "Lenta")]
    public void A() { }

    [Test, Category("Integração")]
    public void B() { }

    [TestMethod]
    [TestCategory("Rápida")]
    public void C() { }
}
"#;
        let found = scan(source, Path::new("a"));
        let traits: Vec<Vec<String>> =
            found.iter().map(|test| test.traits.iter().map(TestTrait::label).collect()).collect();
        assert_eq!(
            traits,
            [
                vec!["Area [Loja]".to_owned(), "Velocidade [Lenta]".to_owned()],
                vec!["Area [Loja]".to_owned(), "Category [Integração]".to_owned()],
                vec!["Area [Loja]".to_owned(), "TestCategory [Rápida]".to_owned()],
            ]
        );
    }

    #[test]
    fn stack_frames_keep_each_line_and_its_place() {
        let frames = stack_frames("   at System.X()\n   at N.T.X() in /tmp/T.cs:line 18\n");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].place, None);
        assert_eq!(frames[1].text, "at N.T.X() in /tmp/T.cs:line 18");
        assert_eq!(frames[1].place, Some(("/tmp/T.cs".into(), 17)));
    }

    #[test]
    fn debug_host_is_recognized_in_any_language() {
        assert_eq!(debug_host("Process Id: 508966, Name: dotnet"), Some(508_966));
        assert_eq!(debug_host("ID do Processo: 42, Nome: testhost"), Some(42));
        assert_eq!(debug_host("Com falha: 1, Aprovado: 3, Total: 4"), None);
    }
}

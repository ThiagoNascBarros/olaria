//! Testes do usuário: onde estão, como escolher quais rodar e o que aconteceu com cada um.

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

/// Atributos que marcam um teste no xUnit, no NUnit e no MSTest.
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

/// Identifica um método de teste como o relatório do `dotnet test` faz.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TestId {
    /// Dois projetos podem ter classes com o mesmo nome.
    pub project: PathBuf,
    /// Nome completo, com `+` antes de uma classe aninhada.
    pub class: String,
    pub method: String,
}

impl TestId {
    /// Classe sem o namespace.
    pub fn class_name(&self) -> &str {
        self.class.rsplit('.').next().unwrap_or(&self.class)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestMethod {
    pub id: TestId,
    pub file: PathBuf,
    /// Linha do nome do método, a partir de 0.
    pub line: usize,
}

/// Procura os testes no código-fonte. Não compila, então funciona até com o projeto quebrado.
///
/// shortcut: vê só atributos conhecidos; os criados pelo usuário a partir deles exigiriam
/// carregar o programa compilado.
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
            // O compilador aceita outras codificações, e os nomes dos testes raramente têm acento.
            let Ok(source) = fs::read(&file) else { continue };
            let source = String::from_utf8_lossy(&source);
            tests.extend(
                find_tests(&source, &project.file).into_iter().map(|(id, line)| TestMethod {
                    id,
                    file: file.clone(),
                    line,
                }),
            );
        }
    }
    tests.sort_by(|a, b| {
        (&a.id.project, &a.id.class, a.line).cmp(&(&b.id.project, &b.id.class, b.line))
    });
    tests
}

/// Testes de um arquivo, com a linha de cada um.
pub fn find_tests(source: &str, project: &Path) -> Vec<(TestId, usize)> {
    let mut parser = Parser::new();
    if parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else { return Vec::new() };
    let mut tests = Vec::new();
    visit(tree.root_node(), source, "", &mut tests);
    let with_project =
        |(class, method, line)| (TestId { project: project.to_path_buf(), class, method }, line);
    tests.into_iter().map(with_project).collect()
}

fn visit(node: Node, source: &str, scope: &str, tests: &mut Vec<(String, String, usize)>) {
    let mut scope = scope.to_owned();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let name = || child.child_by_field_name("name").map(|name| &source[name.byte_range()]);
        match child.kind() {
            "namespace_declaration" => {
                let inner = join(&scope, '.', name().unwrap_or_default());
                visit(child, source, &inner, tests);
            }
            "file_scoped_namespace_declaration" => {
                // Vale para o resto do arquivo, que pode vir dentro ou ao lado dela na árvore.
                scope = name().unwrap_or_default().to_owned();
                visit(child, source, &scope, tests);
            }
            "class_declaration" | "record_declaration" | "struct_declaration" => {
                let nested = matches!(node.kind(), "declaration_list")
                    && node.parent().is_some_and(|parent| parent.kind() != "namespace_declaration");
                let inner =
                    join(&scope, if nested { '+' } else { '.' }, name().unwrap_or_default());
                visit(child, source, &inner, tests);
            }
            "method_declaration" if is_test(child, source) => {
                if let Some(name) = child.child_by_field_name("name") {
                    let method = source[name.byte_range()].to_owned();
                    tests.push((scope.clone(), method, name.start_position().row));
                }
            }
            "declaration_list" => visit(child, source, &scope, tests),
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

/// Expressão para o `--filter` do `dotnet test` rodar só estes testes, com todos os casos deles.
pub fn filter<'a>(tests: impl IntoIterator<Item = &'a TestId>) -> String {
    let one = |id: &TestId| {
        let name = format!("{}.{}", id.class, id.method);
        // O NUnit inclui os argumentos no nome de cada caso.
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

/// Resultado de um caso. Um método com vários dados tem um caso para cada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub id: TestId,
    /// Nome do caso, com os argumentos.
    pub name: String,
    pub outcome: Outcome,
    pub duration: Duration,
    pub message: String,
    pub stack: String,
}

/// Lê o relatório TRX de um projeto.
pub fn read_results(trx: &str, project: &Path) -> Result<Vec<TestResult>, roxmltree::Error> {
    let document = roxmltree::Document::parse(trx.trim_start_matches('\u{feff}'))?;
    let tests: HashMap<_, _> = document
        .descendants()
        .filter(|node| node.has_tag_name("UnitTest"))
        .filter_map(|test| {
            let method = test.children().find(|node| node.has_tag_name("TestMethod"))?;
            // O MSTest pode acrescentar a biblioteca depois de uma vírgula.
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
                id,
            })
        })
        .collect())
}

/// `00:00:01.5` em horas, minutos e segundos.
fn parse_duration(text: &str) -> Option<Duration> {
    let mut parts = text.split(':');
    let hours: f64 = parts.next()?.parse().ok()?;
    let minutes: f64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    Duration::try_from_secs_f64(hours * 3600. + minutes * 60. + seconds).ok()
}

static FRAME: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?m) (/[^\n]+?):\D{1,12}(\d+)\s*$").ok());

/// Primeiro lugar do código citado em um rastreamento de pilha, com a linha a partir de 0.
pub fn stack_location(stack: &str) -> Option<(PathBuf, u32)> {
    let found = FRAME.as_ref()?.captures(stack)?;
    let line = found[2].parse::<u32>().ok()?.checked_sub(1)?;
    Some((Path::new(&found[1]).to_path_buf(), line))
}

static HOST: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[^:,]+: (\d+), [^:,]+: \S+$").ok());

/// Número do processo que espera o depurador, quando esta linha da saída o anuncia.
///
/// O texto em volta é traduzido, então vale só o formato.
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
<Output><ErrorInfo><Message>Esperado: 1</Message><StackTrace>   at System.X()
   at N.T.X() in /tmp/a b/T.cs:line 18</StackTrace></ErrorInfo></Output></UnitTestResult>
<UnitTestResult testId="2" testName="Y" duration="00:00:00" outcome="NotExecuted" /></Results>
<TestDefinitions><UnitTest id="1"><TestMethod className="N.T" name="X" /></UnitTest>
<UnitTest id="2"><TestMethod className="N.T, Lib" name="Y(2)" /></UnitTest></TestDefinitions></TestRun>"#;
        let results = read_results(trx, Path::new("a")).unwrap();
        assert_eq!(results[0].outcome, Outcome::Failed);
        assert_eq!(results[0].duration, Duration::from_millis(1500));
        assert_eq!(results[0].message, "Esperado: 1");
        assert_eq!(stack_location(&results[0].stack), Some(("/tmp/a b/T.cs".into(), 17)));
        assert_eq!(
            results[1].id,
            TestId { project: "a".into(), class: "N.T".into(), method: "Y".into() }
        );
        assert_eq!(results[1].outcome, Outcome::Skipped);
        assert!(read_results("<x", Path::new("a")).is_err());
    }

    #[test]
    fn debug_host_is_recognized_in_any_language() {
        assert_eq!(debug_host("Process Id: 508966, Name: dotnet"), Some(508_966));
        assert_eq!(debug_host("ID do Processo: 42, Nome: testhost"), Some(42));
        assert_eq!(debug_host("Com falha: 1, Aprovado: 3, Total: 4"), None);
    }
}

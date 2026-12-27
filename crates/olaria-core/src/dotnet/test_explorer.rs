//! The Test Explorer tree: how the tests are grouped, filtered and searched, as in Visual Studio.

use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

use crate::dotnet::testing::{Outcome, TestId, TestMethod};

/// Options › Teste: what runs by itself and with which settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TestOptions {
    /// "Executar testes após compilar": a build that succeeds runs the tests.
    pub run_after_build: bool,
    /// The `.runsettings` chosen in "Configurar Configurações de Execução".
    pub run_settings: Option<PathBuf>,
}

/// How the tree is grouped ("Agrupar por").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GroupBy {
    /// Project, namespace and class, Visual Studio's default.
    #[default]
    Hierarchy,
    Outcome,
    Trait,
}

impl GroupBy {
    pub const ALL: [Self; 3] = [Self::Hierarchy, Self::Outcome, Self::Trait];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hierarchy => "Projeto, namespace e classe",
            Self::Outcome => "Estado",
            Self::Trait => "Característica",
        }
    }
}

/// The states shown. A test that never ran counts as "Não executado".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateFilter {
    pub passed: bool,
    pub failed: bool,
    pub skipped: bool,
    pub not_run: bool,
}

impl Default for StateFilter {
    fn default() -> Self {
        Self { passed: true, failed: true, skipped: true, not_run: true }
    }
}

impl StateFilter {
    pub fn allows(&self, outcome: Option<Outcome>) -> bool {
        match outcome {
            Some(Outcome::Passed) => self.passed,
            Some(Outcome::Failed) => self.failed,
            Some(Outcome::Skipped) => self.skipped,
            None => self.not_run,
        }
    }

    pub fn is_all(&self) -> bool {
        *self == Self::default()
    }
}

/// What the tree shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    pub group: GroupBy,
    pub filter: StateFilter,
    /// Text typed in "Pesquisar testes".
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeKey {
    Project(PathBuf),
    Namespace(PathBuf, String),
    Class(PathBuf, String),
    /// A state or a trait, when grouping by them.
    Group(String),
    /// A method, inside the group it is shown in.
    Method(Option<String>, TestId),
}

impl NodeKey {
    pub fn test(&self) -> Option<&TestId> {
        match self {
            Self::Method(_, id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub key: NodeKey,
    pub label: String,
    pub depth: usize,
    /// Tests this node represents.
    pub tests: Vec<TestId>,
    /// File and line of a method, 0-based.
    pub place: Option<(PathBuf, u32)>,
}

/// Namespace of a test class: what comes before the outer class.
pub fn namespace(class: &str) -> &str {
    let outer = class.split('+').next().unwrap_or(class);
    outer.rsplit_once('.').map_or("", |(namespace, _)| namespace)
}

/// Whether a test matches the search: its name or one of its traits, ignoring case.
pub fn matches(test: &TestMethod, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let name = format!("{}.{}", test.id.class, test.id.method).replace('+', ".").to_lowercase();
    name.contains(&query) || test.traits.iter().any(|it| it.label().to_lowercase().contains(&query))
}

/// The rows of the tree, in order. Collapsed nodes hide what is under them.
pub fn build(
    tests: &[TestMethod],
    outcome: impl Fn(&TestId) -> Option<Outcome>,
    view: &View,
    collapsed: &HashSet<NodeKey>,
) -> Vec<Node> {
    let shown: Vec<&TestMethod> = tests
        .iter()
        .filter(|test| view.filter.allows(outcome(&test.id)) && matches(test, &view.query))
        .collect();
    let mut tree = Tree { rows: Vec::new(), collapsed };
    match view.group {
        GroupBy::Hierarchy => tree.hierarchy(&shown),
        GroupBy::Outcome => {
            let states = [
                (Some(Outcome::Failed), "Com falha"),
                (None, "Não executado"),
                (Some(Outcome::Skipped), "Ignorado"),
                (Some(Outcome::Passed), "Aprovado"),
            ];
            for (state, label) in states {
                let group: Vec<_> =
                    shown.iter().copied().filter(|test| outcome(&test.id) == state).collect();
                tree.group(label, &group);
            }
        }
        GroupBy::Trait => {
            let mut groups: BTreeMap<String, Vec<&TestMethod>> = BTreeMap::new();
            let mut without = Vec::new();
            for test in &shown {
                if test.traits.is_empty() {
                    without.push(*test);
                }
                for found in &test.traits {
                    groups.entry(found.label()).or_default().push(test);
                }
            }
            for (label, group) in &groups {
                tree.group(label, group);
            }
            tree.group("Sem características", &without);
        }
    }
    tree.rows
}

struct Tree<'a> {
    rows: Vec<Node>,
    collapsed: &'a HashSet<NodeKey>,
}

impl Tree<'_> {
    /// Adds a node and says whether what is under it shows.
    fn push(&mut self, key: NodeKey, label: String, depth: usize, tests: &[&TestMethod]) -> bool {
        let is_open = !self.collapsed.contains(&key);
        let ids = tests.iter().map(|test| test.id.clone()).collect();
        self.rows.push(Node { key, label, depth, tests: ids, place: None });
        is_open
    }

    fn method(&mut self, group: Option<&str>, test: &TestMethod, label: String, depth: usize) {
        self.rows.push(Node {
            key: NodeKey::Method(group.map(str::to_owned), test.id.clone()),
            label,
            depth,
            tests: vec![test.id.clone()],
            place: Some((test.file.clone(), u32::try_from(test.line).unwrap_or_default())),
        });
    }

    fn hierarchy(&mut self, tests: &[&TestMethod]) {
        type Classes<'t> = BTreeMap<&'t str, Vec<&'t TestMethod>>;
        let mut projects: BTreeMap<&PathBuf, BTreeMap<&str, Classes>> = BTreeMap::new();
        for test in tests {
            let namespaces = projects.entry(&test.id.project).or_default();
            let classes = namespaces.entry(namespace(&test.id.class)).or_default();
            classes.entry(&test.id.class).or_default().push(test);
        }
        for (project, namespaces) in projects {
            let all: Vec<&TestMethod> =
                namespaces.values().flat_map(|it| it.values()).flatten().copied().collect();
            let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if !self.push(NodeKey::Project(project.clone()), name, 0, &all) {
                continue;
            }
            for (namespace, classes) in namespaces {
                let all: Vec<_> = classes.values().flatten().copied().collect();
                let key = NodeKey::Namespace(project.clone(), namespace.to_owned());
                let label =
                    if namespace.is_empty() { "(Sem namespace)" } else { namespace }.to_owned();
                if !self.push(key, label, 1, &all) {
                    continue;
                }
                for (class, methods) in classes {
                    let key = NodeKey::Class(project.clone(), class.to_owned());
                    let label = class.strip_prefix(namespace).unwrap_or(class);
                    let label = label.trim_start_matches('.').replace('+', ".");
                    if !self.push(key, label, 2, &methods) {
                        continue;
                    }
                    for test in methods {
                        self.method(None, test, test.id.method.clone(), 3);
                    }
                }
            }
        }
    }

    /// A state or trait with its tests, by class and method. Empty groups do not show.
    fn group(&mut self, label: &str, tests: &[&TestMethod]) {
        if tests.is_empty()
            || !self.push(NodeKey::Group(label.to_owned()), label.to_owned(), 0, tests)
        {
            return;
        }
        for test in tests {
            let name = format!("{}.{}", test.id.class_name().replace('+', "."), test.id.method);
            self.method(Some(label), test, name, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::dotnet::testing::TestTrait;

    fn test(class: &str, method: &str, traits: &[(&str, &str)]) -> TestMethod {
        TestMethod {
            id: TestId {
                project: "/s/Loja.Testes.csproj".into(),
                class: class.into(),
                method: method.into(),
            },
            file: "/s/T.cs".into(),
            line: 3,
            traits: traits.iter().map(|(name, value)| TestTrait::new(*name, *value)).collect(),
        }
    }

    fn sample() -> Vec<TestMethod> {
        vec![
            test("Loja.Testes.PedidoTestes", "Soma", &[("Category", "Rápida")]),
            test("Loja.Testes.PedidoTestes", "Desconto", &[]),
            test("Loja.Testes.Frete.FreteTestes", "Gratis", &[("Category", "Lenta")]),
            test("Solto", "Sozinho", &[]),
        ]
    }

    fn labels(nodes: &[Node]) -> Vec<String> {
        nodes.iter().map(|node| format!("{}{}", "  ".repeat(node.depth), node.label)).collect()
    }

    #[test]
    fn hierarchy_has_project_namespace_class_and_method() {
        let rows = build(&sample(), |_| None, &View::default(), &HashSet::new());
        assert_eq!(
            labels(&rows),
            [
                "Loja.Testes",
                "  (Sem namespace)",
                "    Solto",
                "      Sozinho",
                "  Loja.Testes",
                "    PedidoTestes",
                "      Soma",
                "      Desconto",
                "  Loja.Testes.Frete",
                "    FreteTestes",
                "      Gratis",
            ]
        );
        assert_eq!(rows[0].tests.len(), 4);
        assert_eq!(rows[10].place, Some(("/s/T.cs".into(), 3)));
    }

    #[test]
    fn collapsed_nodes_hide_their_children() {
        let collapsed = HashSet::from([NodeKey::Namespace(
            "/s/Loja.Testes.csproj".into(),
            "Loja.Testes".into(),
        )]);
        let rows = build(&sample(), |_| None, &View::default(), &collapsed);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[4].label, "Loja.Testes");
        assert_eq!(rows[5].label, "Loja.Testes.Frete");
    }

    #[test]
    fn groups_by_state_and_filters_by_state() {
        let outcomes: HashMap<&str, Outcome> =
            HashMap::from([("Soma", Outcome::Passed), ("Desconto", Outcome::Failed)]);
        let outcome = |id: &TestId| outcomes.get(id.method.as_str()).copied();
        let mut view = View { group: GroupBy::Outcome, ..View::default() };
        let rows = build(&sample(), outcome, &view, &HashSet::new());
        assert_eq!(
            labels(&rows),
            [
                "Com falha",
                "  PedidoTestes.Desconto",
                "Não executado",
                "  FreteTestes.Gratis",
                "  Solto.Sozinho",
                "Aprovado",
                "  PedidoTestes.Soma",
            ]
        );

        view.filter.not_run = false;
        view.filter.passed = false;
        let rows = build(&sample(), outcome, &view, &HashSet::new());
        assert_eq!(labels(&rows), ["Com falha", "  PedidoTestes.Desconto"]);
    }

    #[test]
    fn groups_by_trait_and_searches_names_and_traits() {
        let mut view = View { group: GroupBy::Trait, ..View::default() };
        let rows = build(&sample(), |_| None, &view, &HashSet::new());
        assert_eq!(
            labels(&rows),
            [
                "Category [Lenta]",
                "  FreteTestes.Gratis",
                "Category [Rápida]",
                "  PedidoTestes.Soma",
                "Sem características",
                "  PedidoTestes.Desconto",
                "  Solto.Sozinho",
            ]
        );
        view.group = GroupBy::Hierarchy;
        view.query = "lenta".into();
        let rows = build(&sample(), |_| None, &view, &HashSet::new());
        assert_eq!(rows.last().map(|node| node.label.as_str()), Some("Gratis"));
        assert_eq!(rows.len(), 4);
        view.query = "pedidotestes.SO".into();
        let rows = build(&sample(), |_| None, &view, &HashSet::new());
        assert_eq!(rows.last().map(|node| node.label.as_str()), Some("Soma"));
    }

    #[test]
    fn namespace_comes_before_the_outer_class() {
        assert_eq!(namespace("A.B.T+Inner"), "A.B");
        assert_eq!(namespace("T"), "");
    }
}

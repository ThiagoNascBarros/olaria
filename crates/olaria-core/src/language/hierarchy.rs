//! "Hierarquia de Chamadas" and "Hierarquia de Tipos" (OLARIA-042): the answers of the server and
//! the tree they fill, one level at a time.

use std::{collections::HashMap, path::PathBuf};

use serde_json::{Value, json};

use super::{
    csharp::uri_to_path,
    navigation::{Target, range_of},
};
use crate::navigation::symbols::SymbolKind;

/// What the children of a node are to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Relation {
    CallsTo,
    CallsFrom,
    BaseTypes,
    DerivedTypes,
}

impl Relation {
    pub fn method(self) -> &'static str {
        match self {
            Self::CallsTo => "callHierarchy/incomingCalls",
            Self::CallsFrom => "callHierarchy/outgoingCalls",
            Self::BaseTypes => "typeHierarchy/supertypes",
            Self::DerivedTypes => "typeHierarchy/subtypes",
        }
    }

    fn label(self, item: &Item) -> String {
        match self {
            Self::CallsTo => format!("Chamadas para \"{}\"", item.short_name()),
            Self::CallsFrom => format!("Chamadas de \"{}\"", item.short_name()),
            Self::BaseTypes => "Tipos base".into(),
            Self::DerivedTypes => "Tipos derivados".into(),
        }
    }

    fn is_type(self) -> bool {
        matches!(self, Self::BaseTypes | Self::DerivedTypes)
    }
}

/// A member or a type, as the server described it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// "Loja.Pedido.Somar(decimal)".
    pub label: String,
    pub kind: SymbolKind,
    /// Its name in the code.
    pub target: Target,
    /// Sent back as it came, to ask about it.
    raw: Value,
}

impl Item {
    fn parse(raw: &Value) -> Option<Self> {
        let (name, detail) = (raw["name"].as_str()?, raw["detail"].as_str().unwrap_or_default());
        // The name of a member already starts with its type, which also ends the detail.
        let owner = name.split(['.', '(']).next().unwrap_or(name);
        let namespace = match detail.rsplit_once('.') {
            Some((namespace, last)) if last == owner && name.contains('.') => namespace,
            None if detail == owner && name.contains('.') => "",
            _ => detail,
        };
        Some(Self {
            label: if namespace.is_empty() { name.into() } else { format!("{namespace}.{name}") },
            kind: SymbolKind::from_lsp(raw["kind"].as_u64()?),
            target: Target {
                path: uri_to_path(raw["uri"].as_str()?)?,
                range: range_of(&raw["selectionRange"]),
            },
            raw: raw.clone(),
        })
    }

    /// "Somar", without its type and parameters.
    pub fn short_name(&self) -> &str {
        let name = self.label.split('(').next().unwrap_or(&self.label);
        name.rsplit('.').next().unwrap_or(name)
    }

    /// What to send with [`Relation::method`].
    pub fn params(&self) -> Value {
        json!({"item": self.raw})
    }

    fn key(&self) -> String {
        // The rest of `raw` may change with an edit elsewhere; without data, the place will do.
        match self.raw["data"]["SymbolKeyData"].as_str() {
            Some(key) => key.to_owned(),
            None => format!("{:?}{}", self.target, self.label),
        }
    }
}

/// Reads the answer of `prepareCallHierarchy` or `prepareTypeHierarchy`.
pub fn items(answer: &Value) -> Vec<Item> {
    answer.as_array().into_iter().flatten().filter_map(Item::parse).collect()
}

/// A member that calls or is called, or a related type, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub item: Item,
    /// The calls, or the type itself.
    pub sites: Vec<Target>,
}

/// Reads the answer about how `of` relates to others.
pub fn links(relation: Relation, of: &Item, answer: &Value) -> Vec<Link> {
    let key = match relation {
        Relation::CallsTo => "from",
        Relation::CallsFrom => "to",
        Relation::BaseTypes | Relation::DerivedTypes => {
            let link = |item: Item| Link { sites: vec![item.target.clone()], item };
            return items(answer).into_iter().map(link).collect();
        }
    };
    let link = |call: &Value| {
        let item = Item::parse(&call[key])?;
        let caller = if relation == Relation::CallsTo { &item } else { of };
        let path: PathBuf = caller.target.path.clone();
        let ranges = call["fromRanges"].as_array().into_iter().flatten();
        let sites =
            ranges.map(|range| Target { path: path.clone(), range: range_of(range) }).collect();
        Some(Link { item, sites })
    };
    answer.as_array().into_iter().flatten().filter_map(link).collect()
}

#[derive(Debug, Clone, PartialEq)]
enum Content {
    Item(Link),
    /// "Chamadas para X", under the node of X.
    Relation(Relation),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Children {
    Unknown,
    Asked,
    Known,
}

#[derive(Debug)]
struct Node {
    content: Content,
    depth: usize,
    expanded: bool,
    children: Children,
    ids: Vec<usize>,
    /// For a type under "Tipos base" or "Tipos derivados": its children are more of the same.
    relation: Option<Relation>,
    /// The item it is about.
    item: Item,
}

/// A visible row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: usize,
    pub depth: usize,
    pub label: String,
    /// The icon of an item. `None` for a group like "Chamadas para X".
    pub kind: Option<SymbolKind>,
    pub expanded: bool,
    /// Whether it may have something under it.
    pub expandable: bool,
    pub loading: bool,
}

/// What to ask the server to fill a node.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub node: usize,
    pub relation: Relation,
    pub item: Item,
}

/// The tree of the "Hierarquia" window. Each node asks the server only when it opens.
#[derive(Debug, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    /// Answers already received, so a member met twice is asked once.
    known: HashMap<(Relation, String), Vec<Link>>,
}

impl Tree {
    /// `types` chooses "Hierarquia de Tipos" over "Hierarquia de Chamadas".
    pub fn new(item: Item, types: bool) -> Self {
        let mut tree = Self::default();
        let link = Link { sites: vec![item.target.clone()], item };
        tree.add_item(link, 0, None);
        let relations = match types {
            true => [Relation::BaseTypes, Relation::DerivedTypes],
            false => [Relation::CallsTo, Relation::CallsFrom],
        };
        tree.add_relations(0, relations);
        tree.nodes[0].expanded = true;
        tree
    }

    pub fn root(&self) -> Option<&Item> {
        self.nodes.first().map(|node| &node.item)
    }

    /// The first group of the root, which opens with the window.
    pub fn first_group(&self) -> Option<usize> {
        self.nodes.first()?.ids.first().copied()
    }

    fn add(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn add_item(&mut self, link: Link, depth: usize, relation: Option<Relation>) -> usize {
        self.add(Node {
            item: link.item.clone(),
            content: Content::Item(link),
            depth,
            expanded: false,
            children: Children::Unknown,
            ids: Vec::new(),
            relation,
        })
    }

    fn add_relations(&mut self, parent: usize, relations: [Relation; 2]) {
        let (item, depth) = (self.nodes[parent].item.clone(), self.nodes[parent].depth + 1);
        let ids = relations.map(|relation| {
            self.add(Node {
                content: Content::Relation(relation),
                depth,
                expanded: false,
                children: Children::Unknown,
                ids: Vec::new(),
                relation: Some(relation),
                item: item.clone(),
            })
        });
        self.nodes[parent].ids = ids.to_vec();
        self.nodes[parent].children = Children::Known;
    }

    /// Opens or closes a node. The answer is what to ask the server first, if anything.
    pub fn toggle(&mut self, id: usize) -> Option<Question> {
        let node = self.nodes.get_mut(id)?;
        node.expanded = !node.expanded;
        if !node.expanded || node.children != Children::Unknown {
            return None;
        }
        let Some(relation) = node.relation else {
            self.add_relations(id, [Relation::CallsTo, Relation::CallsFrom]);
            return None;
        };
        let item = node.item.clone();
        if let Some(links) = self.known.get(&(relation, item.key())).cloned() {
            self.fill(id, links);
            return None;
        }
        node.children = Children::Asked;
        Some(Question { node: id, relation, item })
    }

    /// The answer to a [`Question`].
    pub fn answer(&mut self, question: &Question, links: Vec<Link>) {
        self.known.insert((question.relation, question.item.key()), links.clone());
        self.fill(question.node, links);
    }

    /// The server did not answer: the node closes and can be opened again.
    pub fn failed(&mut self, question: &Question) {
        if let Some(node) = self.nodes.get_mut(question.node) {
            node.expanded = false;
            node.children = Children::Unknown;
        }
    }

    fn fill(&mut self, id: usize, links: Vec<Link>) {
        let Some(node) = self.nodes.get(id) else { return };
        let depth = node.depth + 1;
        let relation = node.relation.filter(|relation| relation.is_type());
        let ids = links.into_iter().map(|link| self.add_item(link, depth, relation)).collect();
        self.nodes[id].ids = ids;
        self.nodes[id].children = Children::Known;
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if !self.nodes.is_empty() {
            self.visit(0, &mut rows);
        }
        rows
    }

    fn visit(&self, id: usize, rows: &mut Vec<Row>) {
        let node = &self.nodes[id];
        let (label, kind) = match &node.content {
            Content::Item(link) => (link.item.label.clone(), Some(link.item.kind)),
            Content::Relation(relation) => (relation.label(&node.item), None),
        };
        rows.push(Row {
            id,
            depth: node.depth,
            label,
            kind,
            expanded: node.expanded,
            expandable: node.children != Children::Known || !node.ids.is_empty(),
            loading: node.children == Children::Asked,
        });
        if node.expanded {
            node.ids.iter().for_each(|id| self.visit(*id, rows));
        }
    }

    /// The places the right side lists for a node.
    pub fn sites(&self, id: usize) -> &[Target] {
        match self.nodes.get(id).map(|node| &node.content) {
            Some(Content::Item(link)) => &link.sites,
            _ => &[],
        }
    }

    pub fn parent(&self, id: usize) -> Option<usize> {
        self.nodes.iter().position(|node| node.ids.contains(&id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(name: &str, detail: &str, line: u32) -> Value {
        let range = json!({
            "start": {"line": line, "character": 4},
            "end": {"line": line, "character": 8},
        });
        json!({
            "name": name, "detail": detail, "kind": 6, "uri": "file:///loja/Pedido.cs",
            "range": range, "selectionRange": range, "data": {"SymbolKeyData": name},
        })
    }

    fn item(name: &str, detail: &str) -> Item {
        items(&json!([raw(name, detail, 1)])).remove(0)
    }

    fn calls(key: &str, names: &[&str]) -> Value {
        let range =
            json!({"start": {"line": 9, "character": 1}, "end": {"line": 9, "character": 3}});
        let call = |name: &&str| json!({key: raw(name, "Loja.Caixa", 5), "fromRanges": [range]});
        names.iter().map(call).collect()
    }

    fn labels(tree: &Tree) -> Vec<String> {
        tree.rows().into_iter().map(|row| "  ".repeat(row.depth) + &row.label).collect()
    }

    #[test]
    fn labels_have_the_namespace_once() {
        assert_eq!(
            item("Pedido.Somar(decimal)", "Loja.Pedido").label,
            "Loja.Pedido.Somar(decimal)"
        );
        assert_eq!(item("Pedido", "Loja").label, "Loja.Pedido");
        assert_eq!(item("Pedido.Somar()", "Pedido").label, "Pedido.Somar()");
        assert_eq!(item("Pedido.Somar(Loja.IForma)", "Loja.Pedido").short_name(), "Somar");
    }

    #[test]
    fn each_level_is_asked_when_it_opens_and_only_once() {
        let mut tree = Tree::new(item("Pedido.Somar()", "Loja.Pedido"), false);
        let to = tree.first_group().unwrap();
        let question = tree.toggle(to).unwrap();
        assert_eq!(question.relation, Relation::CallsTo);
        assert!(tree.rows()[1].loading);
        let answer = links(question.relation, &question.item, &calls("from", &["Caixa.Cobrar()"]));
        tree.answer(&question, answer);
        assert_eq!(
            labels(&tree),
            [
                "Loja.Pedido.Somar()",
                "  Chamadas para \"Somar\"",
                "    Loja.Caixa.Cobrar()",
                "  Chamadas de \"Somar\"",
            ]
        );
        // The caller has its own groups, which nobody asked about yet.
        let caller = tree.rows()[2].id;
        assert_eq!(tree.toggle(caller), None);
        assert_eq!(labels(&tree)[3], "      Chamadas para \"Cobrar\"");
        assert_eq!(
            tree.sites(caller),
            [Target { path: "/loja/Pedido.cs".into(), range: (9, 1)..(9, 3) }]
        );
        // Closing and opening asks nothing.
        assert_eq!(tree.toggle(to), None);
        assert_eq!(tree.toggle(to), None);
    }

    #[test]
    fn a_recursive_call_uses_the_answer_it_has() {
        let mut tree = Tree::new(item("Pedido.Somar()", "Loja.Pedido"), false);
        let question = tree.toggle(1).unwrap();
        let answer = links(Relation::CallsTo, &question.item, &calls("from", &["Pedido.Somar()"]));
        tree.answer(&question, answer);
        let again = tree.rows()[2].id;
        tree.toggle(again);
        let group = tree.rows()[3].id;
        assert_eq!(tree.toggle(group), None);
        assert_eq!(tree.rows().len(), 7);
    }

    #[test]
    fn calls_from_are_in_the_file_of_the_caller() {
        let mut caller = raw("Pedido.Somar()", "Loja.Pedido", 1);
        caller["uri"] = "file:///loja/Outro.cs".into();
        let caller = items(&json!([caller])).remove(0);
        let found = links(Relation::CallsFrom, &caller, &calls("to", &["Caixa.Cobrar()"]));
        assert_eq!(found[0].sites[0].path, PathBuf::from("/loja/Outro.cs"));
        assert_eq!(found[0].item.target.path, PathBuf::from("/loja/Pedido.cs"));
    }

    #[test]
    fn types_open_straight_into_more_types() {
        let mut tree = Tree::new(item("Quadrado", "Loja"), true);
        let question = tree.toggle(1).unwrap();
        assert_eq!(question.relation, Relation::BaseTypes);
        let answer = links(question.relation, &question.item, &json!([raw("Forma", "Loja", 2)]));
        tree.answer(&question, answer);
        let base = tree.rows()[2].id;
        let next = tree.toggle(base).unwrap();
        assert_eq!((next.relation, next.item.label.as_str()), (Relation::BaseTypes, "Loja.Forma"));
        tree.answer(&next, Vec::new());
        assert!(!tree.rows()[2].expandable);
        assert_eq!(tree.parent(base), Some(1));
    }

    #[test]
    fn a_failed_question_can_be_asked_again() {
        let mut tree = Tree::new(item("Pedido.Somar()", "Loja.Pedido"), false);
        let question = tree.toggle(1).unwrap();
        tree.failed(&question);
        assert_eq!(tree.toggle(1), Some(question));
    }
}

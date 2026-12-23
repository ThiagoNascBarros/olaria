//! The tree of Class View and of the Object Browser (OLARIA-048): project or library ›
//! namespace › type › base and derived types, which open in turn.

use std::{collections::HashSet, path::PathBuf};

use super::api::{ApiType, SymbolKind, base_type, derived_types, matches};

/// A project or a library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    /// The library; `None` for a project.
    pub library: Option<PathBuf>,
    /// The project file: itself, or one that uses the library.
    pub project: PathBuf,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// A library is only read when it opens.
    Unread,
    Reading,
    Types(Vec<ApiType>),
    Failed(String),
}

impl Group {
    pub fn types(&self) -> &[ApiType] {
        match &self.content {
            Content::Types(types) => types,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Project,
    Library,
    Namespace,
    Type(SymbolKind),
    /// "Tipos base" and "Tipos derivados".
    Folder,
    /// A base that is in no group already read.
    Unknown,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The way to it from the root, which stays the same when the tree changes elsewhere.
    pub id: String,
    pub depth: usize,
    pub label: String,
    pub kind: RowKind,
    pub expandable: bool,
    pub expanded: bool,
    /// Group and position in it, of a type.
    pub target: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Default)]
pub struct Tree {
    pub groups: Vec<Group>,
    expanded: HashSet<String>,
    query: String,
}

/// No one reads more than this; the search says to type more.
const LIMIT: usize = 2000;

impl Tree {
    /// Changes the groups and keeps what was open, by name.
    pub fn set_groups(&mut self, groups: Vec<Group>) {
        self.groups = groups;
    }

    pub fn set_query(&mut self, query: &str) {
        self.query = query.trim().to_owned();
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_expanded(&mut self, id: &str, expanded: bool) {
        match expanded {
            true => self.expanded.insert(id.to_owned()),
            false => self.expanded.remove(id),
        };
    }

    /// The library that opening `id` has to read.
    pub fn unread(&self, id: &str) -> Option<usize> {
        self.groups.iter().position(|it| it.content == Content::Unread && it.id() == id)
    }

    /// Opens the way to a type, and gives its row.
    pub fn reveal(&mut self, group: usize, at: usize) -> Option<String> {
        let found = self.groups.get(group)?;
        let it = found.types().get(at)?;
        let (group, namespace) = (found.id(), format!("{}/{}", found.id(), it.namespace));
        let id = format!("{namespace}/{}", it.name);
        self.expanded.extend([group, namespace]);
        Some(id)
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (at, group) in self.groups.iter().enumerate() {
            match self.query.is_empty() {
                true => self.group(at, group, &mut rows),
                false => self.results(at, group, &mut rows),
            }
            if rows.len() >= LIMIT && !self.query.is_empty() {
                rows.truncate(LIMIT);
                rows.push(note("Há mais resultados. Digite mais letras.".into(), 0, "limit"));
                break;
            }
        }
        rows
    }

    fn row(&self, id: String, depth: usize, label: &str, kind: RowKind) -> Row {
        let expanded = self.expanded.contains(&id);
        Row { id, depth, label: label.to_owned(), kind, expandable: true, expanded, target: None }
    }

    fn group(&self, at: usize, group: &Group, rows: &mut Vec<Row>) {
        let id = group.id();
        let row = self.row(id.clone(), 0, &group.name, group.kind());
        let expanded = row.expanded;
        rows.push(row);
        if !expanded {
            return;
        }
        match &group.content {
            Content::Unread | Content::Reading => rows.push(note("Lendo...".into(), 1, &id)),
            Content::Failed(error) => rows.push(note(error.clone(), 1, &id)),
            Content::Types(types) if types.is_empty() => {
                rows.push(note("Nenhum tipo.".into(), 1, &id));
            }
            Content::Types(types) => {
                self.namespaces(at, &id, types.iter().enumerate(), false, rows);
            }
        }
    }

    /// The types come sorted by namespace.
    fn namespaces<'a>(
        &self,
        group: usize,
        parent: &str,
        types: impl Iterator<Item = (usize, &'a ApiType)>,
        all_open: bool,
        rows: &mut Vec<Row>,
    ) {
        let mut last: Option<(&str, bool)> = None;
        for (at, it) in types {
            let id = format!("{parent}/{}", it.namespace);
            let open = match last {
                Some((namespace, open)) if namespace == it.namespace => open,
                _ => {
                    let label = match it.namespace.as_str() {
                        "" => "(global)",
                        namespace => namespace,
                    };
                    let mut row = self.row(id.clone(), 1, label, RowKind::Namespace);
                    row.expanded |= all_open;
                    let open = row.expanded;
                    rows.push(row);
                    open
                }
            };
            last = Some((&it.namespace, open));
            if open {
                self.api_type((group, at), it, &id, 2, rows);
            }
        }
    }

    fn api_type(
        &self,
        target: (usize, usize),
        it: &ApiType,
        parent: &str,
        depth: usize,
        rows: &mut Vec<Row>,
    ) {
        let id = format!("{parent}/{}", it.name);
        let derived = matches!(it.kind, SymbolKind::Class | SymbolKind::Interface);
        let mut row = self.row(id.clone(), depth, &it.name, RowKind::Type(it.kind));
        row.target = Some(target);
        row.expandable = derived || !it.bases.is_empty();
        row.expanded &= row.expandable;
        let expanded = row.expanded;
        rows.push(row);
        if !expanded {
            return;
        }
        if !it.bases.is_empty() {
            let folder = self.row(format!("{id}/base"), depth + 1, "Tipos base", RowKind::Folder);
            let (open, inside) = (folder.expanded, folder.id.clone());
            rows.push(folder);
            for base in it.bases.iter().filter(|_| open) {
                match self.find(target.0, base) {
                    Some((target, found)) => {
                        self.api_type(target, found, &inside, depth + 2, rows);
                    }
                    None => {
                        let id = format!("{inside}/{base}");
                        let mut row = self.row(id, depth + 2, base, RowKind::Unknown);
                        row.expandable = false;
                        rows.push(row);
                    }
                }
            }
        }
        if derived {
            let id = format!("{id}/derived");
            let folder = self.row(id, depth + 1, "Tipos derivados", RowKind::Folder);
            let (open, inside) = (folder.expanded, folder.id.clone());
            rows.push(folder);
            if open {
                let before = rows.len();
                for (group, content) in self.groups.iter().enumerate() {
                    for found in derived_types(content.types(), it) {
                        let at = content.types().iter().position(|it| std::ptr::eq(it, found));
                        let target = (group, at.unwrap_or_default());
                        self.api_type(target, found, &inside, depth + 2, rows);
                    }
                }
                if rows.len() == before {
                    rows.push(note("Nenhum.".into(), depth + 2, &inside));
                }
            }
        }
    }

    /// First in the same project or library, which is where the names mean the same.
    fn find(&self, near: usize, base: &str) -> Option<((usize, usize), &ApiType)> {
        let near = self.groups.get(near).map(|it| (near, it));
        near.into_iter().chain(self.groups.iter().enumerate()).find_map(|(group, it)| {
            let found = base_type(it.types(), base)?;
            let at = it.types().iter().position(|it| std::ptr::eq(it, found))?;
            Some(((group, at), found))
        })
    }

    /// The types with a name like the search, or with a member that has one.
    fn results(&self, at: usize, group: &Group, rows: &mut Vec<Row>) {
        let is_result = |it: &ApiType| {
            matches(&it.name, &self.query)
                || it.members.iter().any(|member| matches(&member.name, &self.query))
        };
        let found = group.types().iter().enumerate().filter(|(_, it)| is_result(it)).take(LIMIT);
        let mut found = found.peekable();
        if found.peek().is_none() {
            return;
        }
        let id = group.id();
        let mut row = self.row(id.clone(), 0, &group.name, group.kind());
        row.expanded = true;
        rows.push(row);
        self.namespaces(at, &id, found, true, rows);
    }
}

impl Group {
    fn id(&self) -> String {
        match &self.library {
            Some(library) => library.display().to_string(),
            None => self.project.display().to_string(),
        }
    }

    fn kind(&self) -> RowKind {
        if self.library.is_some() { RowKind::Library } else { RowKind::Project }
    }
}

fn note(label: String, depth: usize, parent: &str) -> Row {
    Row {
        id: format!("{parent}/note"),
        depth,
        label,
        kind: RowKind::Note,
        expandable: false,
        expanded: false,
        target: None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::language::class_view::types_of;

    fn tree() -> Tree {
        let source = "namespace Loja; class Documento { } \
                      class Pedido : Documento, IDisposable { void Somar() { } } \
                      class Expresso : Pedido { } enum Situacao { Aberta }";
        let project = Group {
            name: "Loja".into(),
            library: None,
            project: "/loja/Loja.csproj".into(),
            content: Content::Types(types_of(source, Path::new("/loja/Pedido.cs"))),
        };
        let library = Group {
            name: "Humanizer".into(),
            library: Some("/nuget/Humanizer.dll".into()),
            project: "/loja/Loja.csproj".into(),
            content: Content::Unread,
        };
        let mut tree = Tree::default();
        tree.set_groups(vec![project, library]);
        tree
    }

    fn shown(tree: &Tree) -> Vec<String> {
        let line = |row: &Row| format!("{}{}", "  ".repeat(row.depth), row.label);
        tree.rows().iter().map(line).collect()
    }

    fn open(tree: &mut Tree, label: &str) {
        let row = tree.rows().into_iter().rfind(|row| row.label == label).unwrap();
        assert!(row.expandable, "{label}");
        tree.set_expanded(&row.id, true);
    }

    #[test]
    fn opens_down_to_the_base_and_derived_types() {
        let mut tree = tree();
        assert_eq!(shown(&tree), ["Loja", "Humanizer"]);
        open(&mut tree, "Loja");
        assert_eq!(shown(&tree), ["Loja", "  Loja", "Humanizer"]);
        open(&mut tree, "Loja");
        open(&mut tree, "Pedido");
        open(&mut tree, "Tipos base");
        open(&mut tree, "Tipos derivados");
        assert_eq!(
            shown(&tree),
            [
                "Loja",
                "  Loja",
                "    Documento",
                "    Pedido",
                "      Tipos base",
                "        Documento",
                "        IDisposable",
                "      Tipos derivados",
                "        Expresso",
                "    Expresso",
                "    Situacao",
                "Humanizer",
            ]
        );
        assert!(!tree.rows().last().unwrap().expanded);
        assert!(!tree.rows()[10].expandable);
    }

    #[test]
    fn the_search_opens_what_it_finds_in_types_and_members() {
        let mut tree = tree();
        tree.set_query(" somar");
        assert_eq!(shown(&tree), ["Loja", "  Loja", "    Pedido"]);
        assert_eq!(tree.rows()[2].target, Some((0, 1)));
        tree.set_query("nada disso");
        assert!(tree.rows().is_empty());
        let id = tree.reveal(0, 1).unwrap();
        tree.set_query("");
        assert_eq!(tree.rows().iter().find(|row| row.id == id).unwrap().label, "Pedido");
    }

    #[test]
    fn a_library_is_read_when_it_opens() {
        let mut tree = tree();
        let id = tree.rows()[1].id.clone();
        assert_eq!(tree.unread(&id), Some(1));
        tree.set_expanded(&id, true);
        assert_eq!(shown(&tree), ["Loja", "Humanizer", "  Lendo..."]);
        tree.groups[1].content = Content::Failed("Não deu.".into());
        assert_eq!(tree.unread(&id), None);
        assert_eq!(shown(&tree)[2], "  Não deu.");
    }
}

//! The types of a project and their members, read from the source code with tree-sitter
//! (OLARIA-048). It does not compile, so it works even with a broken project.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use ignore::WalkBuilder;
use tree_sitter::{Node, Parser};

use super::api::{ApiMember, ApiType, Place, SymbolKind, summary_of_comment};

/// The files already read, so that a save only reads what changed.
#[derive(Debug, Clone, Default)]
pub struct Cache {
    files: HashMap<PathBuf, (SystemTime, u64, Vec<ApiType>)>,
}

/// The C# files of the project in `dir`, without what the build writes. `others` are the folders of
/// all projects: one inside another has its own files.
pub fn csharp_files(dir: &Path, others: &[PathBuf]) -> impl Iterator<Item = PathBuf> + use<> {
    let skipped: Vec<PathBuf> =
        others.iter().filter(|other| *other != dir && other.starts_with(dir)).cloned().collect();
    WalkBuilder::new(dir)
        .sort_by_file_name(Ord::cmp)
        .filter_entry(move |entry| {
            let name = entry.file_name();
            name != "bin" && name != "obj" && !skipped.iter().any(|it| it == entry.path())
        })
        .build()
        .flatten()
        .map(ignore::DirEntry::into_path)
        .filter(|path| path.extension().is_some_and(|extension| extension == "cs"))
}

impl Cache {
    /// The types of the project in `dir`, by namespace and name, with the parts of a partial type
    /// together. `others` are the folders of other projects, which may be inside this one.
    pub fn project(&mut self, dir: &Path, others: &[PathBuf]) -> Vec<ApiType> {
        let mut types = Vec::new();
        for file in csharp_files(dir, others) {
            types.extend(self.file(&file));
        }
        joined(types)
    }

    fn file(&mut self, path: &Path) -> Vec<ApiType> {
        let Ok(info) = fs::metadata(path) else { return Vec::new() };
        let stamp = (info.modified().unwrap_or(SystemTime::UNIX_EPOCH), info.len());
        if let Some((modified, size, types)) = self.files.get(path)
            && (*modified, *size) == stamp
        {
            return types.clone();
        }
        let source = fs::read(path).unwrap_or_default();
        let types = types_of(&String::from_utf8_lossy(&source), path);
        self.files.insert(path.to_path_buf(), (stamp.0, stamp.1, types.clone()));
        types
    }
}

/// The parts of each partial type as one, in order.
fn joined(mut types: Vec<ApiType>) -> Vec<ApiType> {
    types.sort_by_cached_key(|it| (it.namespace.to_lowercase(), it.name.to_lowercase()));
    let mut all: Vec<ApiType> = Vec::new();
    for part in types {
        let same = |it: &&mut ApiType| it.namespace == part.namespace && it.name == part.name;
        let Some(whole) = all.last_mut().filter(same) else {
            all.push(part);
            continue;
        };
        for base in part.bases {
            if !whole.bases.contains(&base) {
                whole.bases.push(base);
            }
        }
        if whole.summary.is_empty() {
            whole.summary = part.summary;
        }
        whole.members.extend(part.members);
        whole.places.extend(part.places);
    }
    // The order of an enum says something, so it stays.
    for it in all.iter_mut().filter(|it| it.kind != SymbolKind::Enum) {
        it.members.sort_by_cached_key(|member| (group(member.kind), member.name.to_lowercase()));
    }
    all
}

/// Constructors come first, as in Visual Studio, then everything by name.
fn group(kind: SymbolKind) -> u8 {
    u8::from(kind != SymbolKind::Constructor)
}

/// The types declared in a file, nested ones included.
pub fn types_of(source: &str, path: &Path) -> Vec<ApiType> {
    let mut parser = Parser::new();
    if parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else { return Vec::new() };
    let mut file = File { source, path, types: Vec::new() };
    file.scope(tree.root_node(), String::new());
    file.types
}

struct File<'a> {
    source: &'a str,
    path: &'a Path,
    types: Vec<ApiType>,
}

impl File<'_> {
    fn text(&self, node: Node) -> &str {
        &self.source[node.byte_range()]
    }

    fn field(&self, node: Node, name: &str) -> String {
        node.child_by_field_name(name).map(|it| one_line(self.text(it))).unwrap_or_default()
    }

    fn scope(&mut self, node: Node, mut namespace: String) {
        for child in named(node) {
            match child.kind() {
                "namespace_declaration" => {
                    let inner = join(&namespace, &self.field(child, "name"));
                    self.scope(child, inner);
                }
                // Applies to the rest of the file, which comes next to it in the tree.
                "file_scoped_namespace_declaration" => {
                    namespace = self.field(child, "name");
                    self.scope(child, namespace.clone());
                }
                "declaration_list" => self.scope(child, namespace.clone()),
                _ => self.declaration(child, &namespace, ""),
            }
        }
    }

    fn declaration(&mut self, node: Node, namespace: &str, outer: &str) {
        let kind = match node.kind() {
            "class_declaration" => SymbolKind::Class,
            "record_declaration" if has_token(node, "struct") => SymbolKind::Struct,
            "record_declaration" => SymbolKind::Class,
            "struct_declaration" => SymbolKind::Struct,
            "interface_declaration" => SymbolKind::Interface,
            "enum_declaration" => SymbolKind::Enum,
            "delegate_declaration" => SymbolKind::Delegate,
            _ => return,
        };
        let Some(name) = node.child_by_field_name("name") else { return };
        let list = |kind: &str| named(node).into_iter().find(|it| it.kind() == kind);
        let parameters = list("type_parameter_list").map(|it| one_line(self.text(it)));
        let own = self.text(name).to_owned() + &parameters.unwrap_or_default();
        let bases = list("base_list").map(|it| {
            // `record Item(int Id) : Base(Id)` passes arguments to its base.
            let bases = named(it).into_iter().filter(|it| it.kind() != "argument_list");
            bases.map(|it| one_line(self.text(it)).split('(').next().unwrap_or("").to_owned())
        });
        let bases = match kind {
            // What comes after `:` is the number type.
            SymbolKind::Enum => Vec::new(),
            _ => bases.map(Iterator::collect).unwrap_or_default(),
        };
        let qualified = join(outer, &own);
        let mut members = Vec::new();
        let body = node.child_by_field_name("body");
        if node.kind() == "record_declaration"
            && let Some(parameters) = list("parameter_list")
        {
            members.extend(self.positional(parameters));
        }
        for child in body.map(named).unwrap_or_default() {
            members.extend(self.members(child));
        }
        self.types.push(ApiType {
            namespace: namespace.to_owned(),
            name: qualified.clone(),
            kind,
            bases,
            signature: self.signature(node),
            summary: self.summary(node),
            members,
            places: vec![self.place(name)],
        });
        for child in body.map(named).unwrap_or_default() {
            self.declaration(child, namespace, &qualified);
        }
    }

    /// The properties that the parameters of a record declare.
    fn positional(&self, parameters: Node) -> Vec<ApiMember> {
        let parameters = named(parameters).into_iter().filter(|it| it.kind() == "parameter");
        let property = |node: Node| {
            let (kind, name) = (self.field(node, "type"), node.child_by_field_name("name")?);
            let text = self.text(name).to_owned();
            Some(ApiMember {
                label: format!("{text} : {kind}"),
                signature: format!("public {kind} {text} {{ get; init; }}"),
                name: text,
                kind: SymbolKind::Property,
                summary: String::new(),
                place: Some(self.place(name)),
            })
        };
        parameters.filter_map(property).collect()
    }

    /// What a node of a type's body declares. A field declaration may have many names.
    fn members(&self, node: Node) -> Vec<ApiMember> {
        let one = |name: String, label: String, kind, at: Node| {
            let (signature, summary) = (self.signature(node), self.summary(node));
            vec![ApiMember { name, label, kind, signature, summary, place: Some(self.place(at)) }]
        };
        let name = node.child_by_field_name("name");
        let own = name.map(|it| self.text(it).to_owned()).unwrap_or_default();
        let at = name.unwrap_or(node);
        let kind = self.field(node, "type");
        match node.kind() {
            "field_declaration" | "event_field_declaration" => self.fields(node),
            "enum_member_declaration" => {
                let signature = one_line(self.text(node));
                let mut member = one(own.clone(), own, SymbolKind::EnumMember, at);
                member[0].signature = signature;
                member
            }
            "property_declaration" => {
                one(own.clone(), format!("{own} : {kind}"), SymbolKind::Property, at)
            }
            "event_declaration" => {
                one(own.clone(), format!("{own} : {kind}"), SymbolKind::Event, at)
            }
            "indexer_declaration" => {
                let label = format!("this[{}] : {kind}", self.parameters(node));
                one("this".into(), label, SymbolKind::Property, at)
            }
            "constructor_declaration" => {
                let label = format!("{own}({})", self.parameters(node));
                one(own, label, SymbolKind::Constructor, at)
            }
            "destructor_declaration" => {
                let own = format!("~{own}");
                one(own.clone(), format!("{own}()"), SymbolKind::Method, at)
            }
            "method_declaration" => {
                let generic = self.field(node, "type_parameters");
                let label = format!("{own}{generic}({})", self.parameters(node));
                one(own, label, SymbolKind::Method, at)
            }
            "operator_declaration" | "conversion_operator_declaration" => {
                let signature = self.signature(node);
                let from = ["implicit operator", "explicit operator", "operator"]
                    .into_iter()
                    .find_map(|word| signature.find(word));
                let name = from.map(|from| &signature[from..]).unwrap_or_default();
                let name = name.split('(').next().unwrap_or(name).trim().to_owned();
                let label = format!("{name}({})", self.parameters(node));
                one(name, label, SymbolKind::Method, at)
            }
            _ => Vec::new(),
        }
    }

    fn fields(&self, node: Node) -> Vec<ApiMember> {
        let Some(variables) =
            named(node).into_iter().find(|it| it.kind() == "variable_declaration")
        else {
            return Vec::new();
        };
        let kind = match has_token(node, "const") {
            _ if node.kind() == "event_field_declaration" => SymbolKind::Event,
            true => SymbolKind::Constant,
            false => SymbolKind::Field,
        };
        let type_name = self.field(variables, "type");
        // Up to the names: the modifiers and the type.
        let start = self.start(node);
        let end = variables.child_by_field_name("type").map_or(start, |it| it.end_byte());
        let before = one_line(&self.source[start.min(end)..end]);
        let summary = self.summary(node);
        let declared = named(variables).into_iter().filter(|it| it.kind() == "variable_declarator");
        let member = |it: Node| {
            let name = it.child_by_field_name("name")?;
            let text = self.text(name).to_owned();
            // The value matters in a constant.
            let shown = if kind == SymbolKind::Constant { self.text(it) } else { &text };
            Some(ApiMember {
                label: format!("{text} : {type_name}"),
                signature: format!("{before} {}", one_line(shown)),
                name: text,
                kind,
                summary: summary.clone(),
                place: Some(self.place(name)),
            })
        };
        declared.filter_map(member).collect()
    }

    /// Only the types of the parameters: `ref decimal, params int[]`.
    fn parameters(&self, node: Node) -> String {
        let Some(list) = node.child_by_field_name("parameters") else { return String::new() };
        let mut types = Vec::new();
        let mut cursor = list.walk();
        for child in list.named_children(&mut cursor) {
            match child.kind() {
                "parameter" => {
                    let end = child.child_by_field_name("type").map_or(0, |it| it.end_byte());
                    let start = named(child).into_iter().find(|it| it.kind() != "attribute_list");
                    let start = start.map_or(end, |it| it.start_byte());
                    types.push(one_line(&self.source[start.min(end)..end]));
                }
                // The grammar leaves a `params` one loose in the list.
                kind if kind.ends_with("_type") || kind == "generic_name" => {
                    types.push(format!("params {}", one_line(self.text(child))));
                }
                _ => {}
            }
        }
        types.join(", ")
    }

    /// Past the attributes.
    fn start(&self, node: Node) -> usize {
        let mut cursor = node.walk();
        node.children(&mut cursor)
            .find(|it| !matches!(it.kind(), "attribute_list" | "comment"))
            .map_or(node.start_byte(), |it| it.start_byte())
    }

    /// The declaration without attributes, bases and body, in one line.
    fn signature(&self, node: Node) -> String {
        let mut cursor = node.walk();
        let mut end = node.end_byte();
        let mut accessors = String::new();
        for child in node.children(&mut cursor) {
            let stops = matches!(
                child.kind(),
                "base_list"
                    | "declaration_list"
                    | "enum_member_declaration_list"
                    | "block"
                    | "accessor_list"
                    | "arrow_expression_clause"
                    | "constructor_initializer"
                    | "type_parameter_constraints_clause"
                    | ";"
                    | "="
            );
            if stops {
                end = child.start_byte();
                if child.kind() == "accessor_list" {
                    accessors = self.accessors(child);
                } else if matches!(node.kind(), "property_declaration" | "indexer_declaration") {
                    accessors = " { get; }".into();
                }
                break;
            }
        }
        let start = self.start(node);
        one_line(&self.source[start.min(end)..end]) + &accessors
    }

    fn accessors(&self, list: Node) -> String {
        let accessors = named(list).into_iter().filter(|it| it.kind() == "accessor_declaration");
        let words = accessors.map(|it| {
            let start = self.start(it);
            let text = &self.source[start..it.end_byte()];
            let end = text.find(['{', ';', '=']).unwrap_or(text.len());
            format!(" {};", one_line(&text[..end]))
        });
        format!(" {{{} }}", words.collect::<String>())
    }

    fn summary(&self, node: Node) -> String {
        let mut lines = Vec::new();
        let mut before = node.prev_named_sibling();
        while let Some(comment) = before.filter(|it| it.kind() == "comment") {
            let Some(line) = self.text(comment).strip_prefix("///") else { break };
            lines.push(line.trim_end().to_owned());
            before = comment.prev_named_sibling();
        }
        lines.reverse();
        match lines.is_empty() {
            true => String::new(),
            false => summary_of_comment(&lines.join("\n")),
        }
    }

    fn place(&self, node: Node) -> Place {
        let start = node.start_byte();
        let line_start = self.source[..start].rfind('\n').map_or(0, |index| index + 1);
        let column = self.source[line_start..start].encode_utf16().count();
        let number = |it: usize| u32::try_from(it).unwrap_or(0);
        Place {
            path: self.path.to_path_buf(),
            position: (number(node.start_position().row), number(column)),
        }
    }
}

fn named(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

/// Whether one of the words of the declaration is `word`.
fn has_token(node: Node, word: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor).any(|it| {
        it.kind() == word
            || it.kind() == "modifier" && it.child(0).is_some_and(|it| it.kind() == word)
    })
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn join(scope: &str, name: &str) -> String {
    match scope {
        "" => name.to_owned(),
        scope => format!("{scope}.{name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEDIDO: &str = r#"using System;
namespace Loja.Modelos;

/// <summary>Um pedido.</summary>
/// <remarks>Nada.</remarks>
[Serializable]
public partial class Pedido<T>(int id) : Documento, IEnumerable<T> where T : class
{
    private decimal soma, outra;
    public const int Max = 3;
    [Obsolete] public decimal Total { get; private set; } = 0;
    public T this[int i] => default;
    public event Action? Mudou;
    public Pedido() : this(1) { }
    public static Pedido<T> operator +(Pedido<T> a, Pedido<T> b) => a;
    public static implicit operator int(Pedido<T> a) => 1;
    /// <summary>Soma um <see cref="Item"/>.</summary>
    public void Somar<U>([In] ref decimal valor, int vezes = 1) where U : class { }
    public void Varios(string nome, params int[] x) { }
    enum Situacao : byte { Aberto = 1, Fechado }
}
public record struct Ponto(int X) { public int Y => 1; }
public delegate void Aviso(string texto);
"#;

    fn labels(it: &ApiType) -> Vec<&str> {
        it.members.iter().map(|member| member.label.as_str()).collect()
    }

    #[test]
    fn reads_the_types_and_members_of_a_file() {
        let types = types_of(PEDIDO, Path::new("/loja/Pedido.cs"));
        let names: Vec<_> = types.iter().map(|it| (it.full_name(), it.kind)).collect();
        assert_eq!(
            names,
            [
                ("Loja.Modelos.Pedido<T>".to_owned(), SymbolKind::Class),
                ("Loja.Modelos.Pedido<T>.Situacao".to_owned(), SymbolKind::Enum),
                ("Loja.Modelos.Ponto".to_owned(), SymbolKind::Struct),
                ("Loja.Modelos.Aviso".to_owned(), SymbolKind::Delegate),
            ]
        );
        assert_eq!(types[0].bases, ["Documento", "IEnumerable<T>"]);
        assert_eq!(types[0].summary, "Um pedido.");
        assert_eq!(types[0].signature, "public partial class Pedido<T>(int id)");
        assert_eq!(types[0].places[0].position, (6, 21));
        assert_eq!(
            labels(&types[0]),
            [
                "soma : decimal",
                "outra : decimal",
                "Max : int",
                "Total : decimal",
                "this[int] : T",
                "Mudou : Action?",
                "Pedido()",
                "operator +(Pedido<T>, Pedido<T>)",
                "implicit operator int(Pedido<T>)",
                "Somar<U>(ref decimal, int)",
                "Varios(string, params int[])",
            ]
        );
        assert_eq!(labels(&types[1]), ["Aberto", "Fechado"]);
        assert!(types[1].bases.is_empty());
        assert_eq!(labels(&types[2]), ["X : int", "Y : int"]);
    }

    #[test]
    fn signatures_leave_out_the_body() {
        let types = types_of(PEDIDO, Path::new("/loja/Pedido.cs"));
        let signature = |name: &str| {
            let found = types[0].members.iter().find(|it| it.name == name).unwrap();
            (found.signature.as_str(), found.kind)
        };
        assert_eq!(signature("outra"), ("private decimal outra", SymbolKind::Field));
        assert_eq!(signature("Max"), ("public const int Max = 3", SymbolKind::Constant));
        assert_eq!(
            signature("Total"),
            ("public decimal Total { get; private set; }", SymbolKind::Property)
        );
        assert_eq!(signature("this"), ("public T this[int i] { get; }", SymbolKind::Property));
        assert_eq!(signature("Pedido"), ("public Pedido()", SymbolKind::Constructor));
        assert_eq!(signature("Mudou"), ("public event Action? Mudou", SymbolKind::Event));
        assert_eq!(
            signature("Somar"),
            ("public void Somar<U>([In] ref decimal valor, int vezes = 1)", SymbolKind::Method)
        );
        let somar = types[0].members.iter().find(|it| it.name == "Somar").unwrap();
        assert_eq!(somar.summary, "Soma um Item.");
        assert_eq!(somar.place.as_ref().unwrap().position, (17, 16));
        assert_eq!(types[1].members[0].signature, "Aberto = 1");
    }

    #[test]
    fn a_project_joins_partial_types_and_sees_what_changed() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let write = |name: &str, text: &str| {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("B.cs", "namespace N; partial class A { void Um() { } }");
        write("A.cs", "namespace N; partial class A : Base { void Dois() { } A() { } }");
        write("obj/G.cs", "class Gerada { }");
        write("Testes/T.cs", "class Teste { }");
        let others = [dir.to_path_buf(), dir.join("Testes")];
        let mut cache = Cache::default();
        let types = cache.project(dir, &others);
        assert_eq!(types.len(), 1);
        assert_eq!((labels(&types[0]), types[0].places.len()), (vec!["A()", "Dois()", "Um()"], 2));

        write("B.cs", "namespace N; partial class A { void Tres() { } } class B { }");
        let types = cache.project(dir, &others);
        assert_eq!(labels(&types[0]), ["A()", "Dois()", "Tres()"]);
        assert_eq!(types[1].name, "B");
    }
}

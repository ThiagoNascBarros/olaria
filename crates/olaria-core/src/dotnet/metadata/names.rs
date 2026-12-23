//! The types in the signatures of a library, written as C# writes them, and as the ids of the
//! documentation do.

use cildec::{
    CustomMod, Metadata, MethodSig, Param, Rid, TableId, Token, Type, TypeSpecSig, marker,
    tables::{GenericParamRow, TypeDefRow},
};

/// A library may be made to never end; past this, a name is left short.
const MAX_DEPTH: usize = 16;

pub struct Names<'m, 'a> {
    metadata: &'m Metadata<'a>,
}

/// How a type is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    /// `List<int>`
    Code,
    /// `System.Collections.Generic.List{System.Int32}`
    Id,
}

impl<'m, 'a> Names<'m, 'a> {
    pub fn new(metadata: &'m Metadata<'a>) -> Self {
        Self { metadata }
    }

    fn text(&self, index: cildec::StringIndex) -> &'a str {
        self.metadata.strings().str_opt(index).unwrap_or_default()
    }

    /// The outer types and the type itself, with the namespace.
    fn chain(&self, rid: Rid<marker::TypeDef>) -> (String, Vec<&'a str>) {
        let tables = self.metadata.tables();
        let (mut names, mut namespace, mut at) = (Vec::new(), "", Some(rid));
        while let Some(rid) = at.filter(|_| names.len() < MAX_DEPTH) {
            let Ok(row) = tables.row::<TypeDefRow>(rid.get()) else { break };
            names.insert(0, self.text(row.type_name));
            namespace = self.text(row.type_namespace);
            at = tables.enclosing_type(rid).ok().flatten();
        }
        (namespace.to_owned(), names)
    }

    /// The namespace, and the name that the documentation uses: `Loja.Venda`1.Situacao`.
    pub fn full_id(&self, rid: Rid<marker::TypeDef>) -> (String, String) {
        let (namespace, names) = self.chain(rid);
        let id = names.join(".");
        let id = if namespace.is_empty() { id } else { format!("{namespace}.{id}") };
        (namespace, id)
    }

    /// `Venda<T>.Situacao`.
    pub fn definition(&self, rid: Rid<marker::TypeDef>) -> String {
        let parameters = self.parameter_names(Token::from(rid));
        let mut used = 0;
        let (_, names) = self.chain(rid);
        let shown = names.iter().map(|name| {
            let (name, count) = arity(name);
            let own = parameters.get(used..used + count).unwrap_or_default();
            used += count;
            match own.is_empty() {
                true => name.to_owned(),
                false => format!("{name}<{}>", own.join(", ")),
            }
        });
        shown.collect::<Vec<_>>().join(".")
    }

    fn parameter_names(&self, owner: Token) -> Vec<&'a str> {
        let tables = self.metadata.tables();
        let rows = tables.generic_params(owner).unwrap_or_default().into_iter();
        let mut rows: Vec<GenericParamRow> = rows.filter_map(|at| tables.row(at).ok()).collect();
        rows.sort_by_key(|row| row.number);
        rows.iter().map(|row| self.text(row.name)).collect()
    }

    /// `<U>` of a method, or nothing.
    pub fn type_parameters(&self, method: Token) -> String {
        match self.parameter_names(method) {
            names if names.is_empty() => String::new(),
            names => format!("<{}>", names.join(", ")),
        }
    }

    /// `scope` is the type or method the name is in, whose type parameters it may use.
    pub fn type_name(&self, token: Token, scope: Token) -> String {
        self.token(token, scope, Style::Code, 0)
    }

    pub fn show(&self, it: &Type, scope: Token) -> String {
        self.write(it, scope, Style::Code, 0)
    }

    /// The type of a parameter or the result of a method.
    pub fn parameter(&self, it: &Param, scope: Token) -> String {
        let shown = self.show(&it.type_, scope);
        if it.by_ref { format!("ref {shown}") } else { shown }
    }

    pub fn parameter_id(&self, it: &Param, scope: Token) -> String {
        let shown = self.write(&it.type_, scope, Style::Id, 0);
        if it.by_ref { format!("{shown}@") } else { shown }
    }

    /// Whether the result of a setter marks it as `init`.
    pub fn is_init(&self, result: &Param) -> bool {
        let is = |it: &CustomMod| {
            self.token(it.type_token, Token(0), Style::Code, 0) == "IsExternalInit"
        };
        result.custom_mods.iter().any(is)
    }

    /// The type that declares a constructor.
    pub fn declaring_type(&self, constructor: Token) -> Option<String> {
        let tables = self.metadata.tables();
        let owner = match constructor.table()? {
            TableId::MemberRef => tables.member_ref(constructor.rid()).ok()?.class,
            TableId::MethodDef => tables.type_of_method(constructor.as_rid()?).ok()??.into(),
            _ => return None,
        };
        Some(self.type_name(owner, owner))
    }

    fn token(&self, token: Token, scope: Token, style: Style, depth: usize) -> String {
        let tables = self.metadata.tables();
        if depth > MAX_DEPTH {
            return "?".into();
        }
        let (namespace, names) = match token.table() {
            Some(TableId::TypeDef) => match token.as_rid() {
                Some(rid) => self.chain(rid),
                None => return "?".into(),
            },
            Some(TableId::TypeRef) => {
                let (mut names, mut namespace, mut at) = (Vec::new(), "", token);
                // Nested when its scope is another type.
                while at.table() == Some(TableId::TypeRef) && names.len() < MAX_DEPTH {
                    let Ok(row) = tables.type_ref(at.rid()) else { break };
                    names.insert(0, self.text(row.type_name));
                    namespace = self.text(row.type_namespace);
                    at = row.resolution_scope;
                }
                (namespace.to_owned(), names)
            }
            Some(TableId::TypeSpec) => {
                let blob = tables.type_spec(token.rid()).map(|row| row.signature);
                let sig = blob.and_then(|blob| self.metadata.blobs().get(blob));
                return match sig.and_then(TypeSpecSig::parse) {
                    Ok(sig) => self.write(&sig.type_, scope, style, depth + 1),
                    Err(_) => "?".into(),
                };
            }
            _ => return "?".into(),
        };
        if style == Style::Id {
            let name = names.iter().map(|name| arity(name).0).collect::<Vec<_>>().join(".");
            return if namespace.is_empty() { name } else { format!("{namespace}.{name}") };
        }
        if let ("System", [name]) = (namespace.as_str(), names.as_slice())
            && let Some(keyword) = keyword(name)
        {
            return keyword.into();
        }
        names.iter().map(|name| arity(name).0).collect::<Vec<_>>().join(".")
    }

    fn write(&self, it: &Type, scope: Token, style: Style, depth: usize) -> String {
        if depth > MAX_DEPTH {
            return "?".into();
        }
        let inner = |it: &Type| self.write(it, scope, style, depth + 1);
        let primitive = |code: &str, id: &str| match style {
            Style::Code => code.to_owned(),
            Style::Id => format!("System.{id}"),
        };
        match it {
            Type::Void => primitive("void", "Void"),
            Type::Boolean => primitive("bool", "Boolean"),
            Type::Char => primitive("char", "Char"),
            Type::I1 => primitive("sbyte", "SByte"),
            Type::U1 => primitive("byte", "Byte"),
            Type::I2 => primitive("short", "Int16"),
            Type::U2 => primitive("ushort", "UInt16"),
            Type::I4 => primitive("int", "Int32"),
            Type::U4 => primitive("uint", "UInt32"),
            Type::I8 => primitive("long", "Int64"),
            Type::U8 => primitive("ulong", "UInt64"),
            Type::R4 => primitive("float", "Single"),
            Type::R8 => primitive("double", "Double"),
            Type::String => primitive("string", "String"),
            Type::Object => primitive("object", "Object"),
            Type::IntPtr => primitive("nint", "IntPtr"),
            Type::UIntPtr => primitive("nuint", "UIntPtr"),
            Type::TypedByRef => primitive("TypedReference", "TypedReference"),
            Type::Ptr(_, of) => format!("{}*", inner(of)),
            Type::ByRef(of) if style == Style::Id => format!("{}@", inner(of)),
            Type::ByRef(of) => format!("ref {}", inner(of)),
            Type::ValueType(token) | Type::Class(token) => {
                self.token(*token, scope, style, depth + 1)
            }
            Type::Var(at) if style == Style::Id => format!("`{at}"),
            Type::MVar(at) if style == Style::Id => format!("``{at}"),
            Type::Var(at) => self.type_parameter(self.type_of(scope), *at),
            Type::MVar(at) => self.type_parameter(scope, *at),
            Type::SzArray(_, of) => format!("{}[]", inner(of)),
            Type::Array(of, shape) => {
                let rank = usize::try_from(shape.rank).unwrap_or(1).clamp(1, 32);
                let commas = match style {
                    Style::Code => ",".repeat(rank - 1),
                    Style::Id => vec!["0:"; rank].join(","),
                };
                format!("{}[{commas}]", inner(of))
            }
            Type::GenericInst { def, args, .. } => {
                let args: Vec<String> = args.iter().map(inner).collect();
                self.generic(*def, &args, scope, style, depth)
            }
            Type::FnPtr(sig) => self.function(sig, scope, style, depth),
            Type::Modified(_, of) | Type::Pinned(of) => inner(of),
            _ => "?".into(),
        }
    }

    fn generic(
        &self,
        definition: Token,
        args: &[String],
        scope: Token,
        style: Style,
        depth: usize,
    ) -> String {
        let name = self.token(definition, scope, style, depth + 1);
        match (style, name.as_str(), args) {
            (Style::Id, ..) => format!("{name}{{{}}}", args.join(",")),
            (_, "Nullable", [of]) => format!("{of}?"),
            // One alone has no form of its own, and eight or more nest.
            (_, "ValueTuple", args) if (2..8).contains(&args.len()) => {
                format!("({})", args.join(", "))
            }
            _ => format!("{name}<{}>", args.join(", ")),
        }
    }

    fn function(&self, sig: &MethodSig, scope: Token, style: Style, depth: usize) -> String {
        let types = sig.params.iter().chain([&sig.return_type]);
        let types = types.map(|it| self.write(&it.type_, scope, style, depth + 1));
        format!("delegate*<{}>", types.collect::<Vec<_>>().join(", "))
    }

    /// The type a method is in, or the type itself.
    fn type_of(&self, scope: Token) -> Token {
        let method = scope.as_rid::<marker::MethodDef>();
        let owner = method.and_then(|it| self.metadata.tables().type_of_method(it).ok().flatten());
        owner.map_or(scope, Token::from)
    }

    fn type_parameter(&self, owner: Token, at: u32) -> String {
        let names = self.parameter_names(owner);
        let name = usize::try_from(at).ok().and_then(|at| names.get(at));
        name.map_or_else(|| format!("T{at}"), ToString::to_string)
    }
}

/// `List`1` as (`List`, 1).
fn arity(name: &str) -> (&str, usize) {
    match name.rsplit_once('`') {
        Some((name, count)) => (name, count.parse().unwrap_or(0)),
        None => (name, 0),
    }
}

/// The ones that signatures refer to by name, and not by a code of their own.
fn keyword(name: &str) -> Option<&'static str> {
    Some(match name {
        "Object" => "object",
        "String" => "string",
        "Decimal" => "decimal",
        "Void" => "void",
        _ => return None,
    })
}

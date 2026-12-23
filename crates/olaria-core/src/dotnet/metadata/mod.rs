//! The public types and members of a compiled library, for the Object Browser (OLARIA-048). Reads
//! the ECMA-335 tables of the `.dll` and the documentation in the `.xml` beside it. Nothing of
//! the library runs.

pub mod libraries;
mod names;

use std::{collections::HashMap, fs, path::Path};

use cildec::{
    FieldSig, Metadata, MethodSig, PeImage, PropertySig, Rid, TableId, Token, marker,
    tables::{FieldRow, MethodDefRow, ParamRow, TypeDefRow},
};
use roxmltree::Document;

use crate::language::api::{ApiMember, ApiType, SymbolKind, summary};
use names::Names;

#[derive(Debug, thiserror::Error)]
pub enum MetadataError {
    #[error("Não foi possível ler {0}: {1}")]
    Read(String, #[source] std::io::Error),
    #[error("{0} não é uma biblioteca .NET que a Olaria consiga ler.")]
    Format(String),
}

/// The types that code outside the library sees, by namespace and name.
pub fn read(library: &Path) -> Result<Vec<ApiType>, MetadataError> {
    let name = library.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bytes = fs::read(library).map_err(|error| MetadataError::Read(name.clone(), error))?;
    let documentation = fs::read_to_string(library.with_extension("xml")).unwrap_or_default();
    types(&bytes, &documentation).map_err(|_| MetadataError::Format(name))
}

/// The summary of each member, by its id (`M:Loja.Pedido.Somar(System.Decimal)`).
fn summaries(xml: &str) -> HashMap<String, String> {
    let Ok(document) = Document::parse(xml) else { return HashMap::new() };
    let members = document.descendants().filter(|node| node.has_tag_name("member"));
    members
        .filter_map(|node| Some((node.attribute("name")?.to_owned(), summary(node))))
        .filter(|(_, summary)| !summary.is_empty())
        .collect()
}

fn types(bytes: &[u8], documentation: &str) -> cildec::Result<Vec<ApiType>> {
    let image = PeImage::parse(bytes)?;
    let metadata = image.metadata()?;
    let library = Library {
        names: Names::new(&metadata),
        metadata: &metadata,
        summaries: summaries(documentation),
    };
    let mut types = Vec::new();
    for (rid, row) in metadata.tables().iter::<TypeDefRow>() {
        // A strange row must not hide the rest.
        if let Ok(row) = row
            && let Ok(Some(found)) = library.api_type(Rid::new(rid), &row)
        {
            types.push(found);
        }
    }
    types.sort_by_cached_key(|it| (it.namespace.to_lowercase(), it.name.to_lowercase()));
    Ok(types)
}

/// Who sees a member, in the low bits of its flags. The numbers are the same for fields and
/// methods.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Access {
    Hidden,
    Protected,
    ProtectedInternal,
    Public,
}

impl Access {
    fn of(flags: u16) -> Self {
        match flags & 7 {
            4 => Self::Protected,
            5 => Self::ProtectedInternal,
            6 => Self::Public,
            _ => Self::Hidden,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::ProtectedInternal => "protected internal",
            Self::Protected | Self::Hidden => "protected",
        }
    }
}

const STATIC: u16 = 0x10;
const INIT_ONLY: u16 = 0x20;
const LITERAL: u16 = 0x40;
const FINAL: u16 = 0x20;
const VIRTUAL: u16 = 0x40;
const NEW_SLOT: u16 = 0x100;
const ABSTRACT: u16 = 0x400;

struct Library<'m, 'a> {
    names: Names<'m, 'a>,
    metadata: &'m Metadata<'a>,
    summaries: HashMap<String, String>,
}

/// The type whose members are being read.
struct Owner {
    rid: Rid<marker::TypeDef>,
    kind: SymbolKind,
    /// `Loja.Venda`1`, as the documentation writes it.
    id: String,
    /// `Venda`.
    short: String,
}

impl Library<'_, '_> {
    fn text(&self, index: cildec::StringIndex) -> String {
        self.metadata.strings().str_opt(index).unwrap_or_default().to_owned()
    }

    fn summary(&self, id: &str) -> String {
        self.summaries.get(id).cloned().unwrap_or_default()
    }

    /// Whether the type and all those around it are visible.
    fn is_visible(&self, rid: Rid<marker::TypeDef>, flags: u32, depth: usize) -> bool {
        // Public, nested public, nested protected and nested protected internal.
        if !matches!(flags & 7, 1 | 2 | 4 | 7) || depth > 16 {
            return false;
        }
        match self.metadata.tables().enclosing_type(rid) {
            Ok(Some(outer)) => {
                let row = self.metadata.tables().row::<TypeDefRow>(outer.get());
                row.is_ok_and(|row| self.is_visible(outer, row.flags, depth + 1))
            }
            _ => true,
        }
    }

    fn api_type(
        &self,
        rid: Rid<marker::TypeDef>,
        row: &TypeDefRow,
    ) -> cildec::Result<Option<ApiType>> {
        let name = self.text(row.type_name);
        if !self.is_visible(rid, row.flags, 0) || name.starts_with('<') {
            return Ok(None);
        }
        let tables = self.metadata.tables();
        let token = Token::from(rid);
        let base = (!row.extends.is_null()).then(|| self.names.type_name(row.extends, token));
        let is_interface = row.flags & 0x20 != 0;
        let kind = match base.as_deref() {
            _ if is_interface => SymbolKind::Interface,
            Some("Enum") => SymbolKind::Enum,
            Some("ValueType") => SymbolKind::Struct,
            Some("MulticastDelegate") => SymbolKind::Delegate,
            _ => SymbolKind::Class,
        };
        let (namespace, id) = self.names.full_id(rid);
        let shown = self.names.definition(rid);
        let short = shown.rsplit('.').next().unwrap_or(&shown);
        let owner = Owner {
            rid,
            kind,
            short: short.split('<').next().unwrap_or(short).to_owned(),
            id: id.clone(),
        };
        let mut bases = Vec::new();
        if kind == SymbolKind::Class {
            bases.extend(base.filter(|base| base != "object"));
        }
        if matches!(kind, SymbolKind::Class | SymbolKind::Struct | SymbolKind::Interface) {
            for at in tables.interface_impls(rid)? {
                bases.push(self.names.type_name(tables.interface_impl(at)?.interface, token));
            }
        }
        let mut found = ApiType {
            namespace,
            name: shown.clone(),
            kind,
            bases,
            signature: String::new(),
            summary: self.summary(&format!("T:{id}")),
            members: self.members(&owner)?,
            places: Vec::new(),
        };
        found.signature = self.type_signature(row.flags, &found, &owner)?;
        if kind == SymbolKind::Delegate {
            // `Invoke` and its companions are how it works inside.
            found.members.clear();
        }
        found.members.sort_by_cached_key(|it| {
            let first = it.kind == SymbolKind::Constructor || kind == SymbolKind::Enum;
            let name =
                if kind == SymbolKind::Enum { String::new() } else { it.name.to_lowercase() };
            (!first, name)
        });
        Ok(Some(found))
    }

    fn type_signature(&self, flags: u32, it: &ApiType, owner: &Owner) -> cildec::Result<String> {
        let access = match flags & 7 {
            4 => "protected",
            7 => "protected internal",
            _ => "public",
        };
        let (is_abstract, is_sealed) = (flags & 0x80 != 0, flags & 0x100 != 0);
        let short = it.name.rsplit_once('.').map_or(it.name.as_str(), |(_, short)| short);
        // A `.` may be inside the type parameters only in `A.B<T>`, whose last part is right.
        let words = match it.kind {
            SymbolKind::Interface => "interface",
            SymbolKind::Enum => "enum",
            SymbolKind::Struct => "struct",
            SymbolKind::Delegate => {
                let invoke = self
                    .methods(owner)?
                    .into_iter()
                    .find(|(_, row)| self.metadata.strings().str_opt(row.name) == Some("Invoke"));
                let Some((rid, row)) = invoke else { return Ok(String::new()) };
                let sig = MethodSig::parse(self.metadata.blobs().get(row.signature)?)?;
                let method = Token::from(rid);
                let parameters = self.parameters(rid, &sig, method, true)?.join(", ");
                let result = self.names.parameter(&sig.return_type, method);
                return Ok(format!("{access} delegate {result} {short}({parameters})"));
            }
            _ if is_abstract && is_sealed => "static class",
            _ if is_abstract => "abstract class",
            _ if is_sealed => "sealed class",
            _ => "class",
        };
        Ok(format!("{access} {words} {short}"))
    }

    fn methods(
        &self,
        owner: &Owner,
    ) -> cildec::Result<Vec<(Rid<marker::MethodDef>, MethodDefRow)>> {
        let tables = self.metadata.tables();
        let range = tables.method_range(owner.rid)?;
        range.map(|rid| Ok((Rid::new(rid), tables.row(rid)?))).collect()
    }

    fn members(&self, owner: &Owner) -> cildec::Result<Vec<ApiMember>> {
        let mut members = self.fields(owner)?;
        members.extend(self.properties(owner)?);
        members.extend(self.events(owner)?);
        for (rid, row) in self.methods(owner)? {
            members.extend(self.method(owner, rid, &row)?);
        }
        Ok(members)
    }

    fn fields(&self, owner: &Owner) -> cildec::Result<Vec<ApiMember>> {
        let tables = self.metadata.tables();
        let mut members = Vec::new();
        for rid in tables.field_range(owner.rid)? {
            let row: FieldRow = tables.row(rid)?;
            let (access, name) = (Access::of(row.flags), self.text(row.name));
            // `value__` is where an enum keeps its number.
            if access == Access::Hidden || name == "value__" {
                continue;
            }
            let token = Token::new(TableId::Field, rid);
            let sig = FieldSig::parse(self.metadata.blobs().get(row.signature)?)?;
            let shown = self.names.show(&sig.type_, Token::from(owner.rid));
            let value = match row.flags & LITERAL != 0 {
                true => self.constant(token).map(|value| format!(" = {value}")).unwrap_or_default(),
                false => String::new(),
            };
            let summary = self.summary(&format!("F:{}.{name}", owner.id));
            let (kind, label, signature) = if owner.kind == SymbolKind::Enum {
                (SymbolKind::EnumMember, name.clone(), format!("{name}{value}"))
            } else {
                let (kind, words) = match row.flags {
                    flags if flags & LITERAL != 0 => (SymbolKind::Constant, "const "),
                    flags if flags & STATIC != 0 && flags & INIT_ONLY != 0 => {
                        (SymbolKind::Field, "static readonly ")
                    }
                    flags if flags & STATIC != 0 => (SymbolKind::Field, "static "),
                    flags if flags & INIT_ONLY != 0 => (SymbolKind::Field, "readonly "),
                    _ => (SymbolKind::Field, ""),
                };
                let signature = format!("{} {words}{shown} {name}{value}", access.words());
                (kind, format!("{name} : {shown}"), signature)
            };
            members.push(ApiMember { name, label, kind, signature, summary, place: None });
        }
        Ok(members)
    }

    /// The getter and setter, or the ones that add and remove an event handler.
    fn accessors(&self, of: Token) -> cildec::Result<Vec<(u16, MethodDefRow)>> {
        let tables = self.metadata.tables();
        let rows = tables.semantics_for(of)?.into_iter();
        rows.map(|at| {
            let row = tables.method_semantics(at)?;
            Ok((row.semantics, tables.row(row.method.get())?))
        })
        .collect()
    }

    fn properties(&self, owner: &Owner) -> cildec::Result<Vec<ApiMember>> {
        let tables = self.metadata.tables();
        let Some(map) = tables.property_map_of(owner.rid)? else { return Ok(Vec::new()) };
        let mut members = Vec::new();
        for rid in tables.property_range(map)? {
            let row = tables.property(rid)?;
            let accessors = self.accessors(Token::new(TableId::Property, rid))?;
            let Some(most) = accessors.iter().max_by_key(|(_, row)| Access::of(row.flags)) else {
                continue;
            };
            let access = Access::of(most.1.flags);
            if access == Access::Hidden {
                continue;
            }
            let sig = PropertySig::parse(self.metadata.blobs().get(row.type_signature)?)?;
            let scope = Token::from(owner.rid);
            let shown = self.names.parameter(&sig.return_type, scope);
            let mut words = String::new();
            for (semantics, row) in &accessors {
                let own = Access::of(row.flags);
                let word = match semantics {
                    1 if MethodSig::parse(self.metadata.blobs().get(row.signature)?)
                        .is_ok_and(|sig| self.names.is_init(&sig.return_type)) =>
                    {
                        "init"
                    }
                    1 => "set",
                    2 => "get",
                    _ => continue,
                };
                if own == access {
                    words.push_str(&format!(" {word};"));
                } else if own != Access::Hidden {
                    words.push_str(&format!(" {} {word};", own.words()));
                }
            }
            // The setter may come first in the table.
            if let Some(at) = words.find(" get;").filter(|at| *at > 0) {
                let get = words.split_off(at);
                words = get + &words;
            }
            let modifiers = modifiers(most.1.flags, owner.kind);
            let name = self.text(row.name);
            let indexes: Vec<String> =
                sig.params.iter().map(|it| self.names.parameter(it, scope)).collect();
            let id = format!("P:{}.{name}", owner.id);
            let (name, label, call) = if indexes.is_empty() {
                (name.clone(), format!("{name} : {shown}"), name)
            } else {
                let call = format!("this[{}]", indexes.join(", "));
                ("this".to_owned(), format!("{call} : {shown}"), call)
            };
            let arguments: Vec<String> =
                sig.params.iter().map(|it| self.names.parameter_id(it, scope)).collect();
            members.push(ApiMember {
                name,
                label,
                kind: SymbolKind::Property,
                signature: format!("{}{modifiers} {shown} {call} {{{words} }}", access.words()),
                summary: self.summary(&with_arguments(id, &arguments)),
                place: None,
            });
        }
        Ok(members)
    }

    fn events(&self, owner: &Owner) -> cildec::Result<Vec<ApiMember>> {
        let tables = self.metadata.tables();
        let Some(map) = tables.event_map_of(owner.rid)? else { return Ok(Vec::new()) };
        let mut members = Vec::new();
        for rid in tables.event_range(map)? {
            let row = tables.event(rid)?;
            let accessors = self.accessors(Token::new(TableId::Event, rid))?;
            let Some((_, add)) = accessors.first() else { continue };
            let access = Access::of(add.flags);
            if access == Access::Hidden {
                continue;
            }
            let name = self.text(row.name);
            let shown = self.names.type_name(row.event_type, Token::from(owner.rid));
            let modifiers = modifiers(add.flags, owner.kind);
            members.push(ApiMember {
                label: format!("{name} : {shown}"),
                kind: SymbolKind::Event,
                signature: format!("{}{modifiers} event {shown} {name}", access.words()),
                summary: self.summary(&format!("E:{}.{name}", owner.id)),
                name,
                place: None,
            });
        }
        Ok(members)
    }

    fn method(
        &self,
        owner: &Owner,
        rid: Rid<marker::MethodDef>,
        row: &MethodDefRow,
    ) -> cildec::Result<Option<ApiMember>> {
        let (access, name) = (Access::of(row.flags), self.text(row.name));
        // `SpecialName` is on accessors, constructors and operators.
        let special = row.flags & 0x800 != 0;
        let operator = name.strip_prefix("op_").filter(|_| special).map(operator);
        let is_constructor = name == ".ctor";
        if access == Access::Hidden || special && !is_constructor && operator.is_none() {
            return Ok(None);
        }
        let token = Token::from(rid);
        let sig = MethodSig::parse(self.metadata.blobs().get(row.signature)?)?;
        let types = self.parameters(rid, &sig, token, false)?.join(", ");
        let full = self.parameters(rid, &sig, token, true)?.join(", ");
        let result = self.names.parameter(&sig.return_type, token);
        let modifiers = modifiers(row.flags, owner.kind);
        let access = access.words();
        let generic = self.names.type_parameters(token);
        let (shown, kind, signature) = match &operator {
            _ if is_constructor => {
                let short = owner.short.clone();
                let signature = format!("{access} {short}({full})");
                (short, SymbolKind::Constructor, signature)
            }
            Some(operator) if operator.contains("plicit") => {
                let shown = format!("{operator} {result}");
                let signature = format!("{access}{modifiers} {shown}({full})");
                (shown, SymbolKind::Method, signature)
            }
            Some(operator) => {
                let signature = format!("{access}{modifiers} {result} {operator}({full})");
                (operator.clone(), SymbolKind::Method, signature)
            }
            None => {
                let signature = format!("{access}{modifiers} {result} {name}{generic}({full})");
                (name.clone(), SymbolKind::Method, signature)
            }
        };
        let arguments: Vec<String> =
            sig.params.iter().map(|it| self.names.parameter_id(it, token)).collect();
        let arity = match sig.calling_convention.generic_param_count() {
            0 => String::new(),
            count => format!("``{count}"),
        };
        let id = format!("M:{}.{}{arity}", owner.id, name.replace('.', "#"));
        let mut id = with_arguments(id, &arguments);
        if operator.is_some_and(|it| it.contains("plicit")) {
            id = format!("{id}~{}", self.names.parameter_id(&sig.return_type, token));
        }
        Ok(Some(ApiMember {
            label: format!("{shown}{generic}({types})"),
            name: shown,
            kind,
            signature,
            summary: self.summary(&id),
            place: None,
        }))
    }

    /// The parameters, with their names and default values when `full`.
    fn parameters(
        &self,
        method: Rid<marker::MethodDef>,
        sig: &MethodSig,
        scope: Token,
        full: bool,
    ) -> cildec::Result<Vec<String>> {
        let tables = self.metadata.tables();
        let mut rows: HashMap<usize, (u32, ParamRow)> = HashMap::new();
        for rid in tables.param_range(method)? {
            let row: ParamRow = tables.row(rid)?;
            rows.insert(usize::from(row.sequence), (rid, row));
        }
        let is_extension = self.has_attribute(Token::from(method), "ExtensionAttribute")?;
        let mut shown = Vec::new();
        for (index, parameter) in sig.params.iter().enumerate() {
            let row = rows.get(&(index + 1));
            let mut text = self.names.parameter(parameter, scope);
            let token = row.map(|(rid, _)| Token::new(TableId::Param, *rid));
            if let (Some(rest), Some((_, row))) = (text.strip_prefix("ref "), row) {
                // The signature only knows it goes by reference.
                match row.flags & 3 {
                    2 => text = format!("out {rest}"),
                    1 => text = format!("in {rest}"),
                    _ => {}
                }
            }
            if let Some(token) = token
                && (self.has_attribute(token, "ParamArrayAttribute")?
                    || self.has_attribute(token, "ParamCollectionAttribute")?)
            {
                text = format!("params {text}");
            }
            if index == 0 && is_extension {
                text = format!("this {text}");
            }
            if full && let Some((rid, row)) = row {
                text = format!("{text} {}", self.text(row.name));
                // Optional.
                if row.flags & 0x10 != 0 {
                    let value = self.constant(Token::new(TableId::Param, *rid));
                    text = format!("{text} = {}", value.unwrap_or("default".into()));
                }
            }
            shown.push(text);
        }
        Ok(shown)
    }

    fn has_attribute(&self, of: Token, name: &str) -> cildec::Result<bool> {
        let tables = self.metadata.tables();
        for at in tables.custom_attributes(of)? {
            let constructor = tables.custom_attribute(at)?.constructor;
            if self.names.declaring_type(constructor).as_deref() == Some(name) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn constant(&self, of: Token) -> Option<String> {
        let row = self.metadata.tables().constant_of(of).ok()??;
        let bytes = self.metadata.blobs().get(row.value).ok()?;
        let number = |size: usize| -> Option<u64> {
            let mut all = [0; 8];
            all[..size].copy_from_slice(bytes.get(..size)?);
            Some(u64::from_le_bytes(all))
        };
        Some(match row.type_raw & 0xff {
            0x02 => (number(1)? != 0).to_string(),
            0x03 => format!("{:?}", char::from_u32(u32::try_from(number(2)?).ok()?)?),
            0x04 => i8::from_le_bytes([*bytes.first()?]).to_string(),
            0x05 => number(1)?.to_string(),
            0x06 => i16::from_le_bytes(bytes.try_into().ok()?).to_string(),
            0x07 => number(2)?.to_string(),
            0x08 => i32::from_le_bytes(bytes.try_into().ok()?).to_string(),
            0x09 => number(4)?.to_string(),
            0x0a => i64::from_le_bytes(bytes.try_into().ok()?).to_string(),
            0x0b => number(8)?.to_string(),
            0x0c => f32::from_le_bytes(bytes.try_into().ok()?).to_string(),
            0x0d => f64::from_le_bytes(bytes.try_into().ok()?).to_string(),
            0x0e => {
                let (units, _) = bytes.as_chunks::<2>();
                let units: Vec<u16> = units.iter().map(|it| u16::from_le_bytes(*it)).collect();
                format!("{:?}", String::from_utf16_lossy(&units))
            }
            // The only constant of a class is `null`.
            0x12 => "null".to_owned(),
            _ => return None,
        })
    }
}

/// ` static`, ` abstract`, ` virtual`, ` override` or ` sealed override`.
fn modifiers(flags: u16, owner: SymbolKind) -> &'static str {
    let new_slot = flags & NEW_SLOT != 0;
    match owner {
        _ if flags & STATIC != 0 => " static",
        SymbolKind::Interface => "",
        _ if flags & ABSTRACT != 0 && new_slot => " abstract",
        _ if flags & ABSTRACT != 0 => " abstract override",
        _ if flags & VIRTUAL == 0 => "",
        // Implements an interface, which the runtime needs it to be virtual for.
        _ if new_slot && flags & FINAL != 0 => "",
        _ if new_slot => " virtual",
        _ if flags & FINAL != 0 => " sealed override",
        _ => " override",
    }
}

fn with_arguments(id: String, arguments: &[String]) -> String {
    match arguments.is_empty() {
        true => id,
        false => format!("{id}({})", arguments.join(",")),
    }
}

/// `Addition` as `operator +`.
fn operator(name: &str) -> String {
    let symbol = match name.trim_start_matches("Checked") {
        "Implicit" => return "implicit operator".into(),
        "Explicit" => return "explicit operator".into(),
        "Addition" | "UnaryPlus" => "+",
        "Subtraction" | "UnaryNegation" => "-",
        "Multiply" => "*",
        "Division" => "/",
        "Modulus" => "%",
        "BitwiseAnd" => "&",
        "BitwiseOr" => "|",
        "ExclusiveOr" => "^",
        "LeftShift" => "<<",
        "RightShift" => ">>",
        "UnsignedRightShift" => ">>>",
        "Equality" => "==",
        "Inequality" => "!=",
        "LessThan" => "<",
        "GreaterThan" => ">",
        "LessThanOrEqual" => "<=",
        "GreaterThanOrEqual" => ">=",
        "LogicalNot" => "!",
        "OnesComplement" => "~",
        "Increment" => "++",
        "Decrement" => "--",
        "True" => "true",
        "False" => "false",
        other => other,
    };
    match name.starts_with("Checked") {
        true => format!("operator checked {symbol}"),
        false => format!("operator {symbol}"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn library() -> Vec<ApiType> {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/metadata");
        read(&folder.join("Loja.dll")).unwrap()
    }

    #[test]
    fn lists_only_what_code_outside_sees() {
        let types = library();
        let names: Vec<_> = types.iter().map(|it| (it.name.as_str(), it.kind)).collect();
        assert_eq!(
            names,
            [
                ("Aviso", SymbolKind::Delegate),
                ("Documento", SymbolKind::Class),
                ("Extensoes", SymbolKind::Class),
                ("IRepositorio", SymbolKind::Interface),
                ("Ponto", SymbolKind::Struct),
                ("Venda<T>", SymbolKind::Class),
                ("Venda<T>.Situacao", SymbolKind::Enum),
            ]
        );
        assert!(types.iter().all(|it| it.namespace == "Loja"));
        let signatures: Vec<_> = types.iter().map(|it| it.signature.as_str()).collect();
        assert_eq!(
            signatures,
            [
                "public delegate bool Aviso(string texto, int vezes)",
                "public abstract class Documento",
                "public static class Extensoes",
                "public interface IRepositorio",
                "public struct Ponto",
                "public class Venda<T>",
                "public enum Situacao",
            ]
        );
        assert_eq!(types[5].bases, ["Documento", "IComparable<Venda<T>>"]);
    }

    #[test]
    fn members_read_as_the_code_was_written() {
        let types = library();
        let signatures: Vec<_> = types[5].members.iter().map(|it| it.signature.as_str()).collect();
        assert_eq!(
            signatures,
            [
                "public Venda(string cliente)",
                "public int CompareTo(Venda<T> outra)",
                "protected internal decimal? desconto",
                "public void Dicionario(Dictionary<string, (int, long)> mapa, in Guid id, nint* ponteiro, object nada = null)",
                "protected override void Fechar()",
                "public static implicit operator int(Venda<T> a)",
                "public const int Maximo = 3",
                "public event EventHandler<int> Mudou",
                "public static readonly string Nome",
                "public static Venda<T> operator +(Venda<T> a, Venda<T> b)",
                "public virtual int Somar<U>(ref decimal valor, out U saida, List<T[]> itens, params int[] vezes)",
                "public T this[int] { get; }",
                "public override string ToString()",
                "public decimal Total { get; protected set; }",
            ]
        );
        let labels: Vec<_> = types[5].members.iter().map(|it| it.label.as_str()).collect();
        assert_eq!(labels[10], "Somar<U>(ref decimal, out U, List<T[]>, params int[])");
        assert_eq!(labels[13], "Total : decimal");
        assert_eq!(types[2].members[0].signature, "public static string Curto(this string texto)");
        let situations: Vec<_> = types[6].members.iter().map(|it| it.signature.as_str()).collect();
        assert_eq!(situations, ["Aberta = 1", "Fechada = 2"]);
    }

    #[test]
    fn the_documentation_beside_the_library_is_read() {
        let types = library();
        let sale = &types[5];
        assert_eq!(sale.summary, "Uma venda da loja.");
        assert_eq!(sale.members[0].summary, "Cria a venda com o cliente.");
        assert_eq!(sale.members[10].summary, "Soma um valor a Venda.Total.");
    }

    #[test]
    fn a_file_that_is_not_a_library_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("nativa.dll");
        fs::write(&file, b"MZ nada").unwrap();
        let error = read(&file).unwrap_err().to_string();
        assert_eq!(error, "nativa.dll não é uma biblioteca .NET que a Olaria consiga ler.");
    }
}

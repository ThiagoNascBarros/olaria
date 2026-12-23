//! Reads Visual Studio's `.snippet` files (CodeSnippets 1.0.0), so the user can bring theirs.

use roxmltree::{Document, Node};

use super::{Field, Piece, Snippet, SnippetFn, SnippetKinds, SnippetSource};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("O arquivo não é um XML válido: {0}")]
    Xml(String),
    #[error("O arquivo não tem nenhum trecho de código.")]
    Empty,
}

/// Every snippet of a `.snippet` file.
pub fn parse(text: &str, source: SnippetSource) -> Result<Vec<Snippet>, ParseError> {
    let document = Document::parse(text).map_err(|error| ParseError::Xml(error.to_string()))?;
    let snippets: Vec<Snippet> = document
        .descendants()
        .filter(|node| node.has_tag_name_local("CodeSnippet"))
        .filter_map(|node| snippet(node, source.clone()))
        .collect();
    match snippets.is_empty() {
        true => Err(ParseError::Empty),
        false => Ok(snippets),
    }
}

trait LocalName {
    fn has_tag_name_local(&self, name: &str) -> bool;
}

impl LocalName for Node<'_, '_> {
    fn has_tag_name_local(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|child| child.has_tag_name_local(name))
}

fn text_of(node: Node, name: &str) -> String {
    child(node, name).and_then(|child| child.text()).unwrap_or_default().trim().to_owned()
}

fn snippet(node: Node, source: SnippetSource) -> Option<Snippet> {
    let header = child(node, "Header")?;
    let body = child(node, "Snippet")?;
    let code = child(body, "Code")?;
    let mut kinds = SnippetKinds::default();
    if let Some(types) = child(header, "SnippetTypes") {
        for kind in types.children().filter(|child| child.has_tag_name_local("SnippetType")) {
            match kind.text().unwrap_or_default().trim() {
                "Expansion" => kinds.expansion = true,
                "SurroundsWith" => kinds.surrounds_with = true,
                _ => {}
            }
        }
    }
    if kinds == SnippetKinds::default() {
        kinds.expansion = true;
    }
    let shortcut = Some(text_of(header, "Shortcut")).filter(|shortcut| !shortcut.is_empty());
    let fields = child(body, "Declarations").map(declarations).unwrap_or_default();
    let delimiter =
        code.attribute("Delimiter").and_then(|value| value.chars().next()).unwrap_or('$');
    let imports = child(body, "Imports")
        .map(|imports| {
            imports
                .descendants()
                .filter(|node| node.has_tag_name_local("Namespace"))
                .filter_map(|node| node.text())
                .map(|text| text.trim().to_owned())
                .collect()
        })
        .unwrap_or_default();
    Some(Snippet {
        title: text_of(header, "Title"),
        shortcut,
        description: text_of(header, "Description"),
        author: text_of(header, "Author"),
        language: code.attribute("Language").unwrap_or("CSharp").to_owned(),
        kinds,
        body: pieces(code.text().unwrap_or_default(), delimiter, &fields),
        fields,
        imports,
        source,
    })
}

fn declarations(node: Node) -> Vec<Field> {
    node.children()
        .filter(|child| child.has_tag_name_local("Literal") || child.has_tag_name_local("Object"))
        .map(|field| Field {
            id: text_of(field, "ID"),
            default: text_of(field, "Default"),
            tooltip: text_of(field, "ToolTip"),
            function: function(&text_of(field, "Function")),
            editable: field.attribute("Editable").is_none_or(|value| value != "false"),
        })
        .filter(|field| !field.id.is_empty())
        .collect()
}

fn function(text: &str) -> Option<SnippetFn> {
    let (name, argument) = text.split_once('(')?;
    let argument = argument.trim_end_matches(')').trim().to_owned();
    match name.trim() {
        "ClassName" => Some(SnippetFn::ClassName),
        "SimpleTypeName" => Some(SnippetFn::SimpleTypeName(argument)),
        "GenerateSwitchCases" => Some(SnippetFn::GenerateSwitchCases(argument)),
        _ => None,
    }
}

/// Splits the code at its `$id$` marks. `$$` is a `$` of the code; a mark of an undeclared id
/// stays as text, as in Visual Studio.
fn pieces(code: &str, delimiter: char, fields: &[Field]) -> Vec<Piece> {
    let code = code.replace("\r\n", "\n");
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut rest = code.as_str();
    while let Some(start) = rest.find(delimiter) {
        text.push_str(&rest[..start]);
        let after = &rest[start + delimiter.len_utf8()..];
        let Some(end) = after.find(delimiter) else {
            text.push(delimiter);
            rest = after;
            continue;
        };
        let name = &after[..end];
        let piece = match name {
            "" => None,
            "end" => Some(Piece::End),
            "selected" => Some(Piece::Selected),
            _ if fields.iter().any(|field| field.id == name) => Some(Piece::Field(name.to_owned())),
            _ => None,
        };
        match piece {
            Some(piece) => {
                if !text.is_empty() {
                    pieces.push(Piece::Text(std::mem::take(&mut text)));
                }
                pieces.push(piece);
            }
            None if name.is_empty() => text.push(delimiter),
            None => {
                text.push(delimiter);
                text.push_str(name);
                text.push(delimiter);
            }
        }
        rest = &after[end + delimiter.len_utf8()..];
    }
    text.push_str(rest);
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written like the ones Visual Studio ships, with its namespace and CDATA.
    const PROP: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<CodeSnippets xmlns="http://schemas.microsoft.com/VisualStudio/2005/CodeSnippet">
  <CodeSnippet Format="1.0.0">
    <Header>
      <Title>prop</Title>
      <Shortcut>prop</Shortcut>
      <Description>Propriedade autoimplementada</Description>
      <Author>Olaria</Author>
      <SnippetTypes><SnippetType>Expansion</SnippetType></SnippetTypes>
    </Header>
    <Snippet>
      <Declarations>
        <Literal><ID>type</ID><ToolTip>Tipo</ToolTip><Default>int</Default></Literal>
        <Literal><ID>property</ID><ToolTip>Nome</ToolTip><Default>MyProperty</Default></Literal>
      </Declarations>
      <Code Language="csharp"><![CDATA[public $type$ $property$ { get; set; }$end$]]></Code>
    </Snippet>
  </CodeSnippet>
</CodeSnippets>"#;

    #[test]
    fn reads_header_fields_and_code() {
        let snippets = parse(PROP, SnippetSource::Builtin).unwrap();
        let prop = &snippets[0];
        assert_eq!((prop.title.as_str(), prop.name()), ("prop", "prop"));
        assert_eq!(prop.description, "Propriedade autoimplementada");
        assert!(prop.is_csharp() && prop.kinds.expansion && !prop.kinds.surrounds_with);
        assert_eq!(prop.fields[0].default, "int");
        assert_eq!(
            prop.body,
            [
                Piece::Text("public ".into()),
                Piece::Field("type".into()),
                Piece::Text(" ".into()),
                Piece::Field("property".into()),
                Piece::Text(" { get; set; }".into()),
                Piece::End,
            ]
        );
    }

    #[test]
    fn functions_selected_imports_and_dollars() {
        let text = r#"<CodeSnippets><CodeSnippet><Header><Title>x</Title>
            <SnippetTypes><SnippetType>Expansion</SnippetType><SnippetType>SurroundsWith</SnippetType></SnippetTypes></Header>
            <Snippet><Declarations>
              <Literal Editable="false"><ID>classname</ID><Function>ClassName()</Function><Default>Classe</Default></Literal>
              <Literal><ID>expression</ID><Default>valor</Default></Literal>
              <Literal Editable="false"><ID>cases</ID><Function>GenerateSwitchCases($expression$)</Function><Default>default:</Default></Literal>
            </Declarations>
            <Imports><Import><Namespace>System.Linq</Namespace></Import></Imports>
            <Code Language="CSharp">$classname$ $$ $selected$ $nada$ $end$</Code></Snippet></CodeSnippet></CodeSnippets>"#;
        let snippet = parse(text, SnippetSource::Builtin).unwrap().remove(0);
        assert!(snippet.kinds.surrounds_with && snippet.kinds.expansion);
        assert_eq!(snippet.fields[0].function, Some(SnippetFn::ClassName));
        assert!(!snippet.fields[0].editable);
        assert_eq!(
            snippet.fields[2].function,
            Some(SnippetFn::GenerateSwitchCases("$expression$".into()))
        );
        assert_eq!(snippet.imports, ["System.Linq"]);
        assert_eq!(
            snippet.body,
            [
                Piece::Field("classname".into()),
                Piece::Text(" $ ".into()),
                Piece::Selected,
                Piece::Text(" $nada$ ".into()),
                Piece::End,
            ]
        );
    }

    #[test]
    fn bad_files_are_refused() {
        assert!(matches!(parse("<a>", SnippetSource::Builtin), Err(ParseError::Xml(_))));
        assert_eq!(parse("<CodeSnippets/>", SnippetSource::Builtin), Err(ParseError::Empty));
    }
}

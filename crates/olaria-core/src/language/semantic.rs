//! Semantic colors: what each name in the code is, from `textDocument/semanticTokens/range`.

use serde_json::Value;

/// What a name is, for its color. Keywords, strings and comments keep the syntax colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenClass {
    Namespace,
    /// Classes and records.
    Class,
    Struct,
    Interface,
    Enum,
    Delegate,
    TypeParameter,
    Method,
    Property,
    Field,
    Event,
    EnumMember,
    Constant,
    Parameter,
    Local,
    /// `\n` inside a string.
    StringEscape,
    /// Code left out by `#if`.
    Excluded,
}

/// A colored piece of one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticToken {
    pub line: u32,
    /// In UTF-16 units, like the server counts.
    pub start: u32,
    pub length: u32,
    /// `None` when only the modifiers matter.
    pub class: Option<TokenClass>,
    /// `[Obsolete]`, drawn with a line through it.
    pub deprecated: bool,
    /// A variable assigned again, drawn underlined.
    pub reassigned: bool,
}

/// The names behind the numbers of the tokens, from the answer to `initialize`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Legend {
    classes: Vec<Option<TokenClass>>,
    deprecated: u32,
    reassigned: u32,
}

impl Legend {
    /// From the server's `capabilities`. `None` when it has no semantic tokens.
    pub fn from_capabilities(capabilities: &Value) -> Option<Self> {
        let legend = capabilities.get("semanticTokensProvider")?.get("legend")?;
        let names = |key: &str| legend[key].as_array().into_iter().flatten().map(Value::as_str);
        let modifier = |wanted: &str| {
            let found = names("tokenModifiers").position(|name| name == Some(wanted));
            found.and_then(|index| 1u32.checked_shl(index as u32)).unwrap_or(0)
        };
        Some(Self {
            classes: names("tokenTypes").map(|name| class_of(name?)).collect(),
            deprecated: modifier("deprecated"),
            reassigned: modifier("ReassignedVariable"),
        })
    }

    /// Tokens with a color or a line to draw, in the order of the text.
    pub fn decode(&self, response: &Value) -> Vec<SemanticToken> {
        let data: Vec<u32> = response["data"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|number| number.as_u64().unwrap_or(0) as u32)
            .collect();
        let (mut line, mut start) = (0u32, 0u32);
        let (tokens, _) = data.as_chunks::<5>();
        let decoded = tokens.iter().filter_map(|&[lines, columns, length, class, modifiers]| {
            if lines > 0 {
                start = 0;
            }
            line = line.saturating_add(lines);
            start = start.saturating_add(columns);
            let deprecated = modifiers & self.deprecated != 0;
            let reassigned = modifiers & self.reassigned != 0;
            let class = self.classes.get(class as usize).copied().flatten();
            // A namespace cannot be obsolete: it is how Roslyn sends a name with only a modifier.
            let class = class.filter(|class| !(deprecated && *class == TokenClass::Namespace));
            let token = SemanticToken { line, start, length, class, deprecated, reassigned };
            (class.is_some() || deprecated || reassigned).then_some(token)
        });
        decoded.collect()
    }
}

fn class_of(name: &str) -> Option<TokenClass> {
    Some(match name {
        "namespace" => TokenClass::Namespace,
        "class" | "type" | "recordClass" | "module" => TokenClass::Class,
        "struct" | "recordStruct" => TokenClass::Struct,
        "interface" => TokenClass::Interface,
        "enum" => TokenClass::Enum,
        "delegate" => TokenClass::Delegate,
        "typeParameter" => TokenClass::TypeParameter,
        "method" | "extensionMethod" | "function" => TokenClass::Method,
        "property" => TokenClass::Property,
        "field" => TokenClass::Field,
        "event" => TokenClass::Event,
        "enumMember" => TokenClass::EnumMember,
        "constant" => TokenClass::Constant,
        "parameter" => TokenClass::Parameter,
        "variable" => TokenClass::Local,
        "stringEscapeCharacter" => TokenClass::StringEscape,
        "excludedCode" => TokenClass::Excluded,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn legend() -> Legend {
        Legend::from_capabilities(&json!({"semanticTokensProvider": {"legend": {
            "tokenTypes": ["namespace", "class", "parameter", "variable", "method", "keyword",
                "extensionMethod", "recordClass", "field"],
            "tokenModifiers": ["static", "ReassignedVariable", "deprecated"],
        }}}))
        .unwrap()
    }

    fn token(line: u32, start: u32, length: u32, class: TokenClass) -> SemanticToken {
        SemanticToken {
            line,
            start,
            length,
            class: Some(class),
            deprecated: false,
            reassigned: false,
        }
    }

    #[test]
    fn positions_are_relative_to_the_token_before() {
        // `Pedido p` on line 2; `p.Somar` on line 4. The keyword counts for the positions.
        let data = [2, 0, 6, 1, 0, 0, 7, 1, 3, 0, 2, 4, 3, 5, 0, 0, 5, 5, 4, 1];
        let found = legend().decode(&json!({"data": data}));
        assert_eq!(
            found,
            [
                token(2, 0, 6, TokenClass::Class),
                token(2, 7, 1, TokenClass::Local),
                token(4, 9, 5, TokenClass::Method),
            ]
        );
    }

    #[test]
    fn modifiers_become_lines_over_the_text() {
        let found = legend().decode(&json!({"data": [0, 0, 5, 3, 2, 0, 6, 3, 6, 4]}));
        assert_eq!(
            found[0],
            SemanticToken { reassigned: true, ..token(0, 0, 5, TokenClass::Local) }
        );
        assert_eq!(
            found[1],
            SemanticToken { deprecated: true, ..token(0, 6, 3, TokenClass::Method) }
        );
        // Roslyn 5.13 sends the declaration of an obsolete member as a "namespace".
        let declaration = legend().decode(&json!({"data": [0, 4, 6, 0, 4]}));
        assert_eq!(declaration[0].class, None);
        assert!(declaration[0].deprecated);
    }

    #[test]
    fn records_are_classes_and_unknown_answers_are_empty() {
        let found = legend().decode(&json!({"data": [0, 0, 3, 7, 0, 0, 4, 2, 99, 0]}));
        assert_eq!(found, [token(0, 0, 3, TokenClass::Class)]);
        assert!(legend().decode(&Value::Null).is_empty());
        assert_eq!(Legend::from_capabilities(&json!({})), None);
    }
}

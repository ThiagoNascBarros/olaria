//! The refactorings of Editar › Refatorar (OLARIA-043), recognized among the code actions that
//! Roslyn offers for a selection.

use serde_json::Value;

use super::edit_plan::EditPlan;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Refactoring {
    ExtractMethod,
    ExtractInterface,
    EncapsulateField,
    IntroduceLocal,
    IntroduceConstant,
    MoveType,
    SyncNamespace,
}

impl Refactoring {
    pub const ALL: [Self; 7] = [
        Self::ExtractMethod,
        Self::ExtractInterface,
        Self::EncapsulateField,
        Self::IntroduceLocal,
        Self::IntroduceConstant,
        Self::MoveType,
        Self::SyncNamespace,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ExtractMethod => "Extrair Método",
            Self::ExtractInterface => "Extrair Interface",
            Self::EncapsulateField => "Encapsular Campo",
            Self::IntroduceLocal => "Introduzir Variável Local",
            Self::IntroduceConstant => "Introduzir Constante",
            Self::MoveType => "Mover Tipo para Arquivo Próprio",
            Self::SyncNamespace => "Sincronizar Namespace",
        }
    }

    /// The provider in the server, which is what does not change with the language.
    fn provider(self) -> &'static str {
        match self {
            Self::ExtractMethod => "Extract Method Code Action Provider",
            Self::ExtractInterface => "Extract Interface Code Action Provider",
            Self::EncapsulateField => "Encapsulate Field",
            Self::IntroduceLocal | Self::IntroduceConstant => {
                "Introduce Variable Code Action Provider"
            }
            Self::MoveType => "Move Type To File Code Action Provider",
            Self::SyncNamespace => "Sync Namespace and Folder Name Code Action Provider",
        }
    }

    /// Tells apart the actions of one provider. The titles come in the language of the system, so
    /// these are the parts that English and Portuguese share.
    fn has_title(self, title: &str) -> bool {
        let title = title.to_lowercase();
        // What comes from the code, between quotes, says nothing about the action.
        let title = title.split(['\'', '"', '“']).next().unwrap_or_default();
        let has = |part: &str| title.contains(part);
        match self {
            Self::ExtractMethod => !has("local"),
            Self::ExtractInterface | Self::EncapsulateField => true,
            Self::IntroduceLocal => has("local") && !has("consta"),
            Self::IntroduceConstant => has("consta") && !has("local"),
            // Not "Renomear arquivo para", of the same provider.
            Self::MoveType => title.starts_with("mov"),
            Self::SyncNamespace => has("namespace"),
        }
    }

    pub fn matches(self, action: &Value) -> bool {
        let nested = action["data"]["NestedCodeActions"].as_array();
        nested.is_none_or(Vec::is_empty) && self.provides(action) && self.fits(action)
    }

    fn provides(self, action: &Value) -> bool {
        let tags = action["data"]["CustomTags"].as_array();
        tags.is_some_and(|tags| tags.iter().any(|tag| tag == self.provider()))
    }

    fn fits(self, action: &Value) -> bool {
        action["title"].as_str().is_some_and(|title| self.has_title(title))
    }

    /// The action to run, in the answer of `textDocument/codeAction`: the first that fits, also
    /// among those inside others. The one for a single occurrence comes before the one for all.
    pub fn find(self, actions: &Value) -> Option<&Value> {
        actions.as_array()?.iter().find_map(|action| {
            if self.matches(action) {
                return Some(action);
            }
            // Those inside do not say their provider; the one around does.
            let nested = action["data"]["NestedCodeActions"].as_array()?;
            nested.iter().find(|nested| self.provides(action) && self.fits(nested))
        })
    }

    /// Which ones the server offers.
    pub fn offered(actions: &Value) -> Vec<Self> {
        Self::ALL.into_iter().filter(|it| it.find(actions).is_some()).collect()
    }

    /// Whether what it creates gets a name that only the user can choose.
    fn names_something(self) -> bool {
        matches!(self, Self::ExtractMethod | Self::IntroduceLocal | Self::IntroduceConstant)
    }

    /// Where the name the server made up is in the text after the refactoring, to rename it.
    pub fn made_up_name(self, plan: &EditPlan) -> Option<usize> {
        if !self.names_something() {
            return None;
        }
        let [file] = &plan.files[..] else { return None };
        let after = file.after();
        // How much the changes before moved the text of each one.
        let mut moved = 0;
        for change in &file.changes {
            let start = change.range.start + moved;
            if let Some(at) = self.name_in(&change.added) {
                return after.is_char_boundary(start + at).then_some(start + at);
            }
            moved = moved + change.added.len() - change.removed.len();
        }
        None
    }

    fn name_in(self, added: &str) -> Option<usize> {
        if self == Self::ExtractMethod {
            return added.find("NewMethod");
        }
        // `decimal v = …`: the word before the first equals sign.
        let before = added[..added.find(" = ")?].trim_end();
        let start = before.rfind(|c: char| !c.is_alphanumeric() && c != '_')?;
        Some(start + before[start..].chars().next()?.len_utf8())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        editing::edits::PositionEdit,
        language::edit_plan::{Draft, Operation},
    };

    fn action(title: &str, tag: &str) -> Value {
        json!({"title": title, "data": {"CustomTags": [tag], "NestedCodeActions": null}})
    }

    fn inside(title: &str) -> Value {
        json!({"title": title, "data": {"CustomTags": [], "NestedCodeActions": null}})
    }

    const VARIABLE: &str = "Introduce Variable Code Action Provider";

    /// The answers of Roslyn 5.13 in the two languages, over an expression, a class, a field and a
    /// namespace. What follows each title is in the order the server sends it.
    #[test]
    fn finds_what_the_server_offers_in_either_language() {
        let extract = "Extract Method Code Action Provider";
        let namespace = "Sync Namespace and Folder Name Code Action Provider";
        let mut constants = action("Introduzir a constante", VARIABLE);
        constants["data"]["NestedCodeActions"] = json!([
            inside("Introduzir constante para \"1.5m\""),
            inside("Introduzir constante para todas as ocorrências de \"1.5m\""),
            inside("Introduzir constante local para \"1.5m\""),
        ]);
        let portuguese = json!([
            constants,
            action("Introduzir local para \"constante + 1\"", VARIABLE),
            action("Introduzir local para todas as ocorrências de \"constante + 1\"", VARIABLE),
            action("Extrair a função local", extract),
            action("Extrair método", extract),
            action("Extrair a interface...", "Extract Interface Code Action Provider"),
            action("Encapsular campo: \"total\" (e usar propriedade)", "Encapsulate Field"),
            action("Renomear arquivo para Cupom.cs", "Move Type To File Code Action Provider"),
            action("Mover tipo para Cupom.cs", "Move Type To File Code Action Provider"),
            action("Mover o arquivo para 'Errado'", namespace),
            action("Alterar o namespace para 'Loja'", namespace),
        ]);
        let mut constants = action("Introduce constant", VARIABLE);
        constants["data"]["NestedCodeActions"] = json!([
            inside("Introduce constant for '1.5m'"),
            inside("Introduce constant for all occurrences of '1.5m'"),
            inside("Introduce local constant for '1.5m'"),
        ]);
        let english = json!([
            constants,
            action("Introduce local for 'constant + 1'", VARIABLE),
            action("Introduce local for all occurrences of 'constant + 1'", VARIABLE),
            action("Extract local function", extract),
            action("Extract method", extract),
            action("Extract interface...", "Extract Interface Code Action Provider"),
            action("Encapsulate field: 'total' (and use property)", "Encapsulate Field"),
            action("Rename file to Cupom.cs", "Move Type To File Code Action Provider"),
            action("Move type to Cupom.cs", "Move Type To File Code Action Provider"),
            action("Move file to 'Errado'", namespace),
            action("Change namespace to 'Loja'", namespace),
        ]);
        let titles = |actions: &Value| {
            Refactoring::ALL
                .map(|it| it.find(actions).unwrap()["title"].as_str().unwrap().to_owned())
        };
        assert_eq!(
            titles(&portuguese),
            [
                "Extrair método",
                "Extrair a interface...",
                "Encapsular campo: \"total\" (e usar propriedade)",
                "Introduzir local para \"constante + 1\"",
                "Introduzir constante para \"1.5m\"",
                "Mover tipo para Cupom.cs",
                "Alterar o namespace para 'Loja'",
            ]
        );
        assert_eq!(
            titles(&english),
            [
                "Extract method",
                "Extract interface...",
                "Encapsulate field: 'total' (and use property)",
                "Introduce local for 'constant + 1'",
                "Introduce constant for '1.5m'",
                "Move type to Cupom.cs",
                "Change namespace to 'Loja'",
            ]
        );
    }

    #[test]
    fn only_what_is_there_is_offered() {
        let actions = json!([
            action("Extract local function", "Extract Method Code Action Provider"),
            action("Introduce local constant for '2'", VARIABLE),
            action("Introduce local for 'a + b'", VARIABLE),
            action("Generate constructor 'Venda()'", "Generate Constructor"),
        ]);
        assert_eq!(Refactoring::offered(&actions), [Refactoring::IntroduceLocal]);
        assert!(Refactoring::offered(&Value::Null).is_empty());
    }

    fn plan(text: &str, edits: Vec<PositionEdit>) -> EditPlan {
        let mut draft = Draft::default();
        draft.run(vec![Operation::Edit("/a.cs".into(), edits)], |_| Some(text.into())).unwrap();
        draft.plan()
    }

    #[test]
    fn the_made_up_name_is_found() {
        let edit = |at: (u32, u32), to: (u32, u32), text: &str| PositionEdit {
            range: at..to,
            new_text: text.into(),
        };
        let extracted = plan(
            "// é\nvar a = 1;\nreturn a;\n",
            vec![edit((1, 0), (1, 10), "int a = NewMethod();")],
        );
        let at = Refactoring::ExtractMethod.made_up_name(&extracted).unwrap();
        assert!(extracted.files[0].after()[at..].starts_with("NewMethod();"));

        let local = plan(
            "return total * 2;\n",
            vec![edit((0, 0), (0, 0), "decimal v = total * 2;\n"), edit((0, 7), (0, 16), "v")],
        );
        let at = Refactoring::IntroduceLocal.made_up_name(&local).unwrap();
        assert!(local.files[0].after()[at..].starts_with("v = total"));
        assert_eq!(Refactoring::EncapsulateField.made_up_name(&local), None);
    }
}

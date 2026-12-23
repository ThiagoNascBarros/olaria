//! What the C# server can do about one row of the error list (OLARIA-045), read from its answer
//! to `textDocument/codeAction`. The titles come in the language of the system, so the actions
//! are told apart by the code in their path and by their place.

use serde_json::{Value, json};

/// Where "Corrigir todos" goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixScope {
    Document,
    Project,
    Solution,
}

impl FixScope {
    pub const ALL: [Self; 3] = [Self::Document, Self::Project, Self::Solution];

    pub fn label(self) -> &'static str {
        match self {
            Self::Document => "Documento",
            Self::Project => "Projeto",
            Self::Solution => "Solução",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Document => "Document",
            Self::Project => "Project",
            Self::Solution => "Solution",
        }
    }
}

/// What can be asked about the problem. Each value is the action to resolve.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Offers {
    /// `#pragma warning disable` around the line.
    pub in_source: Option<Value>,
    /// `GlobalSuppressions.cs`.
    pub in_file: Option<Value>,
    pub severity: bool,
    fix_all: Option<Value>,
}

impl Offers {
    /// `actions` answers a request with a diagnostic of this `code` in the context, which the
    /// server sends back in the fixes for it.
    pub fn read(actions: &Value, code: &str) -> Self {
        let actions = || actions.as_array().into_iter().flatten();
        let about = |action: &&Value| {
            let codes = action["diagnostics"].as_array().into_iter().flatten();
            codes.into_iter().any(|diagnostic| diagnostic["code"] == code)
        };
        let fix_all = actions().filter(about).find(|action| fixes_all(action)).cloned();
        let mut offers = Self { fix_all, ..Self::default() };
        // In order: "Suppress X", then maybe "Configure X code style" and "Configure X severity".
        for group in groups(actions().flat_map(nested), code) {
            let single = || group.iter().filter(|action| !fixes_all(action));
            if group.iter().any(|action| fixes_all(action)) {
                offers.in_source = single().next().map(|action| (*action).clone());
                // The third one, an attribute, comes only along with the second.
                offers.in_file = single().nth(1).map(|action| (*action).clone());
            } else {
                offers.severity |= group.len() == SEVERITIES;
            }
        }
        offers
    }

    pub fn fixes(&self) -> bool {
        self.fix_all.is_some()
    }

    /// The parameters of `codeAction/resolveFixAll`.
    pub fn fix_all(&self, scope: FixScope) -> Option<Value> {
        let action = self.fix_all.as_ref()?;
        Some(json!({"title": action["title"], "data": data(action), "scope": scope.key()}))
    }

    pub fn fix_title(&self) -> Option<&str> {
        // "Fix All: Remove unused variable".
        let title = self.fix_all.as_ref()?["title"].as_str()?;
        Some(title.split_once(": ").map_or(title, |(_, title)| title))
    }
}

const SEVERITIES: usize = 5;

fn data(action: &Value) -> &Value {
    match &action["data"] {
        Value::Null => &action["command"]["arguments"][0],
        data => data,
    }
}

fn nested(action: &Value) -> impl Iterator<Item = &Value> {
    data(action)["NestedCodeActions"].as_array().into_iter().flatten()
}

fn fixes_all(action: &Value) -> bool {
    data(action)["FixAllFlavors"].as_array().is_some_and(|flavors| !flavors.is_empty())
}

/// The actions about `code`, each group apart, by the second step of their path.
fn groups<'a>(actions: impl Iterator<Item = &'a Value>, code: &str) -> Vec<Vec<&'a Value>> {
    let mut groups: Vec<(&str, Vec<&Value>)> = Vec::new();
    for action in actions {
        let Some(name) = data(action)["CodeActionPath"][1].as_str() else { continue };
        if !name.split(|c: char| !c.is_alphanumeric()).any(|word| word == code) {
            continue;
        }
        match groups.last_mut().filter(|(last, _)| *last == name) {
            Some((_, group)) => group.push(action),
            None => groups.push((name, vec![action])),
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(group: &str, title: &str, all: bool) -> Value {
        let flavors = if all { json!(["Document", "Project", "Solution"]) } else { json!(null) };
        json!({"title": title, "data": {
            "CodeActionPath": ["Suprimir ou configurar problemas", group, title],
            "FixAllFlavors": flavors,
        }})
    }

    /// The shape of what Roslyn 5.13 answers about a local that is never read.
    fn answer() -> Value {
        let mut leaves = vec![
            leaf("Suprimir CS0219", "na Origem", false),
            leaf("Suprimir CS0219", "Corrigir tudo: na Origem", true),
        ];
        leaves.extend(["1", "2", "3", "4", "5"].map(|it| leaf("Configurar CS0219", it, false)));
        for title in ["na Origem", "no Arquivo", "na Origem (atributo)"] {
            leaves.push(leaf("Suprimir IDE0059", title, false));
            leaves.push(leaf("Suprimir IDE0059", title, true));
        }
        leaves.extend(["a", "b"].map(|it| leaf("Configurar IDE0059 estilo", it, false)));
        leaves.extend(["1", "2", "3", "4", "5"].map(|it| leaf("Configurar IDE0059", it, false)));
        json!([
            {"title": "Fix All: Remover atribuição", "diagnostics": [],
             "data": {"FixAllFlavors": ["Document"], "CodeActionPath": ["Remover atribuição"]}},
            {"title": "Remover variável", "diagnostics": [{"code": "CS0219"}], "data": {}},
            {"title": "Fix All: Remover variável", "diagnostics": [{"code": "CS0219"}],
             "data": {"FixAllFlavors": ["Document"], "Range": 1}},
            {"title": "Suprimir ou configurar problemas", "command": {"arguments": [
                {"NestedCodeActions": leaves}]}},
        ])
    }

    fn path(action: &Option<Value>) -> String {
        action.as_ref().map(|it| it["data"]["CodeActionPath"].to_string()).unwrap_or_default()
    }

    #[test]
    fn finds_the_actions_of_the_code() {
        let offers = Offers::read(&answer(), "CS0219");
        assert!(path(&offers.in_source).contains("CS0219\",\"na Origem"));
        assert_eq!(offers.in_file, None);
        assert!(offers.severity && offers.fixes());
        assert_eq!(offers.fix_title(), Some("Remover variável"));
        let all = offers.fix_all(FixScope::Project).unwrap();
        assert_eq!((&all["scope"], &all["data"]["Range"]), (&json!("Project"), &json!(1)));

        let offers = Offers::read(&answer(), "IDE0059");
        assert!(path(&offers.in_source).contains("IDE0059\",\"na Origem\""));
        assert!(path(&offers.in_file).contains("no Arquivo"));
        assert!(offers.severity && !offers.fixes());
    }

    #[test]
    fn an_error_of_the_compiler_offers_nothing() {
        assert_eq!(Offers::read(&answer(), "CS0103"), Offers::default());
        assert_eq!(Offers::read(&answer(), "CS021"), Offers::default());
        assert_eq!(Offers::read(&Value::Null, "CS0219"), Offers::default());
    }
}

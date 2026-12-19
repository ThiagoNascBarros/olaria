//! What the properties screen shows for each property, and the edits behind its switches.

use std::collections::HashMap;

use super::{
    CATALOG, Control, Csproj, CsprojEdit, Evaluated, Found, Item, Origin, PropertySpec, Scope,
};
use crate::support::fuzzy;

/// One property as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyState {
    pub spec: &'static PropertySpec,
    /// The value in the field: the one in the `.csproj`, else the evaluated one.
    pub value: String,
    /// Written in the `.csproj` without a condition (the reset button shows).
    pub local: bool,
    /// Where an inherited value comes from (not local).
    pub origin: Option<Origin>,
    /// One value per configuration, when "Especificar valor por configuração" is on.
    pub per_config: Vec<(Scope, String)>,
    /// A condition Olaria does not edit: the control is read only.
    pub locked: Option<String>,
}

/// `Debug | Any CPU`, as Visual Studio labels a configuration.
pub fn scope_label(scope: &Scope) -> String {
    match scope {
        Scope::All => "Todas as configurações".to_owned(),
        Scope::Config { configuration, platform: None } => configuration.clone(),
        Scope::Config { configuration, platform: Some(platform) } => {
            let platform =
                if platform.eq_ignore_ascii_case("AnyCPU") { "Any CPU" } else { platform };
            format!("{configuration} | {platform}")
        }
    }
}

/// Debug and Release on Any CPU, plus every other configuration the project names.
pub fn configurations(csproj: &Csproj) -> Vec<Scope> {
    let mut scopes =
        vec![Scope::config("Debug", Some("AnyCPU")), Scope::config("Release", Some("AnyCPU"))];
    for property in &csproj.properties {
        if let Found::Scope(scope @ Scope::Config { .. }) = &property.found
            && !scopes.iter().any(|known| known.same(scope))
        {
            scopes.push(scope.clone());
        }
    }
    scopes
}

/// The `<Using>` items, for the "Using globais" table.
pub fn usings(csproj: &Csproj) -> Vec<Item> {
    csproj.items.iter().filter(|item| item.kind == "Using").cloned().collect()
}

pub fn states(
    csproj: &Csproj,
    evaluated: &HashMap<String, Evaluated>,
    configurations: &[Scope],
) -> Vec<PropertyState> {
    CATALOG
        .iter()
        .map(|spec| {
            if spec.control == Control::BuildEvent {
                let command = csproj.event(spec.name).unwrap_or_default().to_owned();
                let local = !command.is_empty();
                return PropertyState {
                    spec,
                    value: command,
                    local,
                    origin: None,
                    per_config: Vec::new(),
                    locked: None,
                };
            }
            let scopes = csproj.scopes_of(spec.name);
            let locked = scopes.iter().find_map(|found| match found {
                Found::Unknown(condition) => Some(condition.clone()),
                Found::Scope(_) => None,
            });
            let has_config = scopes.iter().any(|f| matches!(f, Found::Scope(Scope::Config { .. })));
            let per_config = match spec.per_config && has_config {
                true => configurations
                    .iter()
                    .map(|scope| {
                        let value = csproj
                            .value(spec.name, scope)
                            .or_else(|| csproj.value(spec.name, &Scope::All));
                        (scope.clone(), value.unwrap_or_default().to_owned())
                    })
                    .collect(),
                false => Vec::new(),
            };
            let local = csproj.value(spec.name, &Scope::All);
            let found = evaluated.get(spec.name);
            PropertyState {
                spec,
                value: local
                    .map(str::to_owned)
                    .or_else(|| found.map(|e| e.value.clone()))
                    .unwrap_or_default(),
                local: local.is_some(),
                origin: match local {
                    Some(_) => None,
                    None => found.map(|e| e.origin.clone()).filter(|o| *o != Origin::Project),
                },
                per_config,
                locked,
            }
        })
        .collect()
}

fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// How well a property answers the search: by label (fuzzy), MSBuild name or description
/// (contained). `None` hides it.
pub fn search_score(spec: &PropertySpec, query: &str) -> Option<i32> {
    let query = fold(query.trim());
    if query.is_empty() {
        return Some(0);
    }
    let label = fold(spec.label);
    if label.contains(&query) || fold(spec.name).contains(&query) {
        return Some(1000 - i32::try_from(label.len()).unwrap_or(0));
    }
    if fold(spec.description).contains(&query) {
        return Some(10);
    }
    fuzzy::score(&query, &label).filter(|score| *score > 0)
}

/// Turning "Especificar valor por configuração" on copies the value to each configuration;
/// turning it off keeps the first configuration's value for all.
pub fn per_config_edits(
    state: &PropertyState,
    on: bool,
    configurations: &[Scope],
) -> Vec<CsprojEdit> {
    let name = state.spec.name.to_owned();
    if on {
        // An empty value would write nothing: `$(Name)` keeps what MSBuild already has.
        let value = match state.value.is_empty() {
            true => format!("$({name})"),
            false => state.value.clone(),
        };
        let mut edits = vec![CsprojEdit::RemoveProperty { name: name.clone(), scope: Scope::All }];
        edits.extend(
            configurations.iter().map(|scope| CsprojEdit::set(&name, scope.clone(), &value)),
        );
        return edits;
    }
    let first = state.per_config.first().map(|(_, value)| value.clone()).unwrap_or_default();
    let mut edits: Vec<CsprojEdit> = state
        .per_config
        .iter()
        .map(|(scope, _)| CsprojEdit::RemoveProperty { name: name.clone(), scope: scope.clone() })
        .collect();
    edits.push(CsprojEdit::set(&name, Scope::All, &first));
    edits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dotnet::csproj::{apply, spec};

    const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <Nullable>enable</Nullable>
    <DefineConstants>TRACE</DefineConstants>
  </PropertyGroup>
  <PropertyGroup Condition="'$(TargetFramework)'=='net10.0'">
    <AllowUnsafeBlocks>true</AllowUnsafeBlocks>
  </PropertyGroup>
  <ItemGroup>
    <Using Include="System.Text.Json" />
  </ItemGroup>
  <Target Name="PostBuild" AfterTargets="PostBuildEvent">
    <Exec Command="echo fim" />
  </Target>
</Project>
"#;

    fn state<'a>(states: &'a [PropertyState], name: &str) -> &'a PropertyState {
        states.iter().find(|s| s.spec.name == name).unwrap()
    }

    #[test]
    fn shows_local_inherited_locked_and_events() {
        let csproj = Csproj::parse(PROJECT).unwrap();
        let evaluated = HashMap::from([(
            "LangVersion".to_owned(),
            Evaluated {
                value: "preview".into(),
                origin: Origin::BuildProps("/x/Directory.Build.props".into()),
            },
        )]);
        let configs = configurations(&csproj);
        let states = states(&csproj, &evaluated, &configs);
        assert_eq!(states.len(), CATALOG.len());
        let nullable = state(&states, "Nullable");
        assert!(nullable.local && nullable.value == "enable" && nullable.origin.is_none());
        let lang = state(&states, "LangVersion");
        assert!(!lang.local);
        assert_eq!(lang.value, "preview");
        assert!(matches!(lang.origin, Some(Origin::BuildProps(_))));
        assert!(state(&states, "AllowUnsafeBlocks").locked.is_some());
        assert_eq!(state(&states, "PostBuild").value, "echo fim");
        assert!(state(&states, "PreBuild").value.is_empty());
        assert_eq!(usings(&csproj)[0].include, "System.Text.Json");
    }

    #[test]
    fn per_configuration_on_and_off() {
        let csproj = Csproj::parse(PROJECT).unwrap();
        let configs = configurations(&csproj);
        assert_eq!(
            configs.iter().map(scope_label).collect::<Vec<_>>(),
            ["Debug | Any CPU", "Release | Any CPU"]
        );
        let before = states(&csproj, &HashMap::new(), &configs);
        let define = state(&before, "DefineConstants");
        assert!(define.per_config.is_empty());
        let on = apply(PROJECT, &per_config_edits(define, true, &configs)).unwrap();
        let debug = &configs[0];
        let on = apply(&on, &[CsprojEdit::set("DefineConstants", debug.clone(), "TRACE;LOCAL")])
            .unwrap();
        let csproj = Csproj::parse(&on).unwrap();
        let after = states(&csproj, &HashMap::new(), &configurations(&csproj));
        let define = state(&after, "DefineConstants");
        assert_eq!(
            define.per_config,
            [(configs[0].clone(), "TRACE;LOCAL".into()), (configs[1].clone(), "TRACE".into())]
        );
        assert!(!define.local);
        let off = apply(&on, &per_config_edits(define, false, &configs)).unwrap();
        let csproj = Csproj::parse(&off).unwrap();
        assert_eq!(csproj.value("DefineConstants", &Scope::All), Some("TRACE;LOCAL"));
        assert_eq!(csproj.scopes_of("DefineConstants"), [Found::Scope(Scope::All)]);
    }

    #[test]
    fn turning_on_an_empty_value_keeps_the_inherited_one() {
        let csproj = Csproj::parse(PROJECT).unwrap();
        let configs = configurations(&csproj);
        let all = states(&csproj, &HashMap::new(), &configs);
        let mut empty = state(&all, "DefineConstants").clone();
        empty.value.clear();
        let on = apply(PROJECT, &per_config_edits(&empty, true, &configs)).unwrap();
        let csproj = Csproj::parse(&on).unwrap();
        assert_eq!(csproj.value("DefineConstants", &configs[1]), Some("$(DefineConstants)"));
    }

    #[test]
    fn searches_label_name_and_description() {
        let nullable = spec("Nullable").unwrap();
        assert!(search_score(nullable, "nullable").is_some());
        assert!(search_score(nullable, "anulável").is_some());
        assert!(search_score(spec("LangVersion").unwrap(), "versao").is_some());
        assert!(search_score(spec("LangVersion").unwrap(), "nullable").is_none());
        assert_eq!(search_score(nullable, " "), Some(0));
        assert_eq!(scope_label(&Scope::config("Release", Some("x64"))), "Release | x64");
    }
}

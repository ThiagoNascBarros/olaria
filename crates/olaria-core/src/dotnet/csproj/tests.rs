use super::*;

const SDK: &str = r#"<Project Sdk="Microsoft.NET.Sdk">

  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <!-- o framework da loja -->
    <TargetFramework>net10.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
    <Nullable>disable</Nullable>
  </PropertyGroup>

  <PropertyGroup Condition="'$(Configuration)|$(Platform)'=='Release|AnyCPU'">
    <DefineConstants>TRACE</DefineConstants>
  </PropertyGroup>

  <ItemGroup>
    <Using Include="System.Text.Json" />
  </ItemGroup>

</Project>
"#;

fn set(name: &str, value: &str) -> CsprojEdit {
    CsprojEdit::set(name, Scope::All, value)
}

/// Lines of `after` that differ from `before`, in pairs (before, after); added lines pair with "".
fn changed_lines(before: &str, after: &str) -> Vec<(String, String)> {
    let old: Vec<&str> = before.split('\n').collect();
    let new: Vec<&str> = after.split('\n').collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail =
        old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let old_mid = &old[head..old.len() - tail];
    let new_mid = &new[head..new.len() - tail];
    let len = old_mid.len().max(new_mid.len());
    (0..len)
        .map(|i| {
            let get = |side: &[&str]| side.get(i).map(|s| (*s).to_owned()).unwrap_or_default();
            (get(old_mid), get(new_mid))
        })
        .collect()
}

#[test]
fn reads_values_scopes_items_and_events() {
    let csproj = Csproj::parse(SDK).unwrap();
    assert_eq!(csproj.value("Nullable", &Scope::All), Some("disable"));
    assert_eq!(csproj.value("nullable", &Scope::All), Some("disable"));
    let release = Scope::config("Release", Some("AnyCPU"));
    assert_eq!(csproj.value("DefineConstants", &release), Some("TRACE"));
    assert_eq!(csproj.value("DefineConstants", &Scope::All), None);
    assert_eq!(csproj.scopes_of("DefineConstants"), vec![Found::Scope(release)]);
    assert_eq!(csproj.items[0].kind, "Using");
    assert_eq!(csproj.items[0].include, "System.Text.Json");
    assert!(csproj.events.is_empty());
}

#[test]
fn changing_a_value_changes_only_its_line() {
    let after = apply(SDK, &[set("Nullable", "enable")]).unwrap();
    assert_eq!(
        changed_lines(SDK, &after),
        [("    <Nullable>disable</Nullable>".into(), "    <Nullable>enable</Nullable>".into())]
    );
}

#[test]
fn keeps_crlf_tabs_and_comments() {
    let text = SDK.replace("  ", "\t").replace('\n', "\r\n");
    let after = apply(&text, &[set("Nullable", "enable"), set("LangVersion", "preview")]).unwrap();
    let expected = text.replace(
        "<Nullable>disable</Nullable>",
        "<Nullable>enable</Nullable>\r\n\t\t<LangVersion>preview</LangVersion>",
    );
    assert_eq!(after, expected);
}

#[test]
fn a_new_property_goes_to_the_end_of_the_unconditional_group() {
    let after = apply(SDK, &[set("AssemblyName", "Loja & Cia")]).unwrap();
    assert_eq!(
        changed_lines(SDK, &after),
        [("".into(), "    <AssemblyName>Loja &amp; Cia</AssemblyName>".into())]
    );
    assert_eq!(
        Csproj::parse(&after).unwrap().value("AssemblyName", &Scope::All),
        Some("Loja & Cia")
    );
}

#[test]
fn per_configuration_values_use_or_create_the_conditional_group() {
    let release = Scope::config("Release", Some("AnyCPU"));
    let debug = Scope::config("Debug", Some("AnyCPU"));
    let after = apply(
        SDK,
        &[
            CsprojEdit::set("DefineConstants", release.clone(), "TRACE;LOJA"),
            CsprojEdit::set("DefineConstants", debug.clone(), "TRACE;LOCAL"),
        ],
    )
    .unwrap();
    let csproj = Csproj::parse(&after).unwrap();
    assert_eq!(csproj.value("DefineConstants", &release), Some("TRACE;LOJA"));
    assert_eq!(csproj.value("DefineConstants", &debug), Some("TRACE;LOCAL"));
    assert!(after.contains(
        "  </PropertyGroup>\n\n  <PropertyGroup Condition=\"'$(Configuration)|$(Platform)'=='Debug|AnyCPU'\">\n    <DefineConstants>TRACE;LOCAL</DefineConstants>\n  </PropertyGroup>\n\n  <ItemGroup>"
    ));
    // Back to one value: the conditional groups go away.
    let single = apply(
        &after,
        &[
            CsprojEdit::RemoveProperty { name: "DefineConstants".into(), scope: release },
            CsprojEdit::RemoveProperty { name: "DefineConstants".into(), scope: debug },
            set("DefineConstants", "TRACE"),
        ],
    )
    .unwrap();
    assert!(!single.contains("Condition"));
    assert!(!single.contains("\n\n\n"), "{single}");
    assert_eq!(
        Csproj::parse(&single).unwrap().value("DefineConstants", &Scope::All),
        Some("TRACE")
    );
}

#[test]
fn an_empty_value_removes_the_line_without_leaving_a_blank_one() {
    let after = apply(SDK, &[set("ImplicitUsings", "")]).unwrap();
    assert_eq!(after, SDK.replace("    <ImplicitUsings>enable</ImplicitUsings>\n", ""));
    let unchanged = apply(SDK, &[set("Missing", "")]).unwrap();
    assert_eq!(unchanged, SDK);
}

#[test]
fn the_last_definition_is_the_one_edited() {
    let text = SDK.replace(
        "    <Nullable>disable</Nullable>\n",
        "    <Nullable>disable</Nullable>\n    <Nullable>warnings</Nullable>\n",
    );
    assert_eq!(Csproj::parse(&text).unwrap().value("Nullable", &Scope::All), Some("warnings"));
    let after = apply(&text, &[set("Nullable", "enable")]).unwrap();
    assert!(after.contains("<Nullable>disable</Nullable>\n    <Nullable>enable</Nullable>"));
}

#[test]
fn self_closing_and_empty_elements_get_a_value() {
    let text = SDK
        .replace("<Nullable>disable</Nullable>", "<Nullable />")
        .replace("<ImplicitUsings>enable</ImplicitUsings>", "<ImplicitUsings></ImplicitUsings>");
    let after =
        apply(&text, &[set("Nullable", "enable"), set("ImplicitUsings", "disable")]).unwrap();
    assert!(after.contains("<Nullable>enable</Nullable>"));
    assert!(after.contains("<ImplicitUsings>disable</ImplicitUsings>"));
}

#[test]
fn unknown_conditions_are_read_but_not_edited() {
    let text = SDK.replace(
        "'$(Configuration)|$(Platform)'=='Release|AnyCPU'",
        "'$(TargetFramework)'=='net10.0'",
    );
    let csproj = Csproj::parse(&text).unwrap();
    assert!(matches!(&csproj.scopes_of("DefineConstants")[0], Found::Unknown(_)));
    let after = apply(&text, &[set("DefineConstants", "X")]).unwrap();
    assert!(after.contains("<DefineConstants>TRACE</DefineConstants>"));
    assert_eq!(Csproj::parse(&after).unwrap().value("DefineConstants", &Scope::All), Some("X"));
}

#[test]
fn a_project_without_groups_gets_one() {
    let text = "<Project Sdk=\"Microsoft.NET.Sdk\">\n</Project>\n";
    let after = apply(text, &[set("OutputType", "Exe")]).unwrap();
    assert_eq!(
        after,
        "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    <OutputType>Exe</OutputType>\n  </PropertyGroup>\n</Project>\n"
    );
}

#[test]
fn items_are_added_replaced_and_removed() {
    let static_math = vec![("Static".to_owned(), "true".to_owned())];
    let after = apply(
        SDK,
        &[CsprojEdit::SetItem {
            kind: "Using".into(),
            include: "System.Math".into(),
            metadata: static_math,
        }],
    )
    .unwrap();
    assert!(after.contains(
        "    <Using Include=\"System.Text.Json\" />\n    <Using Include=\"System.Math\" Static=\"true\" />\n  </ItemGroup>"
    ));
    let alias = vec![("Alias".to_owned(), "Json".to_owned())];
    let after = apply(
        &after,
        &[
            CsprojEdit::SetItem {
                kind: "Using".into(),
                include: "System.Text.Json".into(),
                metadata: alias,
            },
            CsprojEdit::RemoveItem { kind: "Using".into(), include: "System.Math".into() },
        ],
    )
    .unwrap();
    assert!(
        after.contains("    <Using Include=\"System.Text.Json\" Alias=\"Json\" />\n  </ItemGroup>")
    );
    let gone = apply(
        &after,
        &[CsprojEdit::RemoveItem { kind: "Using".into(), include: "System.Text.Json".into() }],
    )
    .unwrap();
    assert!(!gone.contains("ItemGroup"));
    assert!(Csproj::parse(&gone).is_ok());
}

#[test]
fn build_events_are_targets_with_exec() {
    let command = "echo \"antes\"\necho <fim>";
    let after = apply(
        SDK,
        &[CsprojEdit::SetTarget { name: "PreBuild".into(), exec: Some(command.into()) }],
    )
    .unwrap();
    assert!(after.contains(
        "  <Target Name=\"PreBuild\" BeforeTargets=\"PreBuildEvent\">\n    <Exec Command=\"echo &quot;antes&quot;&#xA;echo &lt;fim&gt;\" />\n  </Target>\n\n</Project>"
    ));
    assert_eq!(Csproj::parse(&after).unwrap().event("PreBuild"), Some(command));
    let changed = apply(
        &after,
        &[CsprojEdit::SetTarget {
            name: "PreBuild".into(),
            exec: Some("dotnet tool restore".into()),
        }],
    )
    .unwrap();
    assert_eq!(Csproj::parse(&changed).unwrap().event("PreBuild"), Some("dotnet tool restore"));
    let removed =
        apply(&changed, &[CsprojEdit::SetTarget { name: "PreBuild".into(), exec: None }]).unwrap();
    assert_eq!(removed, SDK);
    let wrong = apply(SDK, &[CsprojEdit::SetTarget { name: "Build".into(), exec: None }]);
    assert!(matches!(wrong, Err(CsprojError::Target(_))));
}

#[test]
fn edits_the_file_keeping_the_byte_order_mark() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Loja.csproj");
    std::fs::write(&file, format!("\u{feff}{SDK}")).unwrap();
    edit_file(&file, &[set("Nullable", "enable")]).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with('\u{feff}'));
    assert_eq!(Csproj::read(&file).unwrap().value("Nullable", &Scope::All), Some("enable"));
    assert!(matches!(Csproj::parse("<Solution />"), Err(CsprojError::NotProject)));
    assert!(matches!(Csproj::parse("<Project"), Err(CsprojError::Xml(_))));
}

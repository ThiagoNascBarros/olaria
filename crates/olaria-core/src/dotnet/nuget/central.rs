//! Central Package Management: the versions live in `Directory.Packages.props` and the projects
//! write `<PackageReference Include="X" />` without a version.

use std::{
    collections::BTreeMap,
    fs,
    ops::Range,
    path::{Path, PathBuf},
};

use roxmltree::{Document, Node};

pub const FILE: &str = "Directory.Packages.props";
const ENABLE: &str = "ManagePackageVersionsCentrally";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CentralPackages {
    pub file: PathBuf,
    /// Package id → version.
    pub versions: BTreeMap<String, String>,
    pub transitive_pinning: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum CentralError {
    #[error("{} não é um XML válido: {message}", file.display())]
    Invalid { file: PathBuf, message: String },
}

fn elements<'a, 'input>(node: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    node.descendants().filter(Node::is_element)
}

fn property(document: &Document, name: &str) -> bool {
    elements(document.root_element())
        .find(|e| e.tag_name().name() == name)
        .and_then(|e| e.text())
        .is_some_and(|text| text.trim().eq_ignore_ascii_case("true"))
}

impl CentralPackages {
    /// The `Directory.Packages.props` that applies to `dir`, when it turns central management on.
    pub fn find(dir: &Path) -> Option<Self> {
        let file = dir.ancestors().map(|dir| dir.join(FILE)).find(|file| file.is_file())?;
        let text = fs::read_to_string(&file).ok()?;
        Self::parse(&file, &text).ok().flatten()
    }

    /// `None` when the file does not turn central management on.
    pub fn parse(file: &Path, text: &str) -> Result<Option<Self>, CentralError> {
        let invalid = |e: roxmltree::Error| CentralError::Invalid {
            file: file.to_path_buf(),
            message: e.to_string(),
        };
        let document = Document::parse(text.trim_start_matches('\u{feff}')).map_err(invalid)?;
        if !property(&document, ENABLE) {
            return Ok(None);
        }
        let versions = elements(document.root_element())
            .filter(|e| e.tag_name().name() == "PackageVersion")
            .filter_map(|e| {
                Some((e.attribute("Include")?.to_owned(), e.attribute("Version")?.to_owned()))
            })
            .collect();
        Ok(Some(Self {
            file: file.to_path_buf(),
            versions,
            transitive_pinning: property(&document, "CentralPackageTransitivePinningEnabled"),
        }))
    }

    pub fn version_of(&self, id: &str) -> Option<&str> {
        self.versions
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(id))
            .map(|(_, v)| v.as_str())
    }
}

fn replace(text: &str, range: Range<usize>, with: &str) -> String {
    format!("{}{with}{}", &text[..range.start], &text[range.end..])
}

/// Indentation of the line where `position` is.
fn indent_at(text: &str, position: usize) -> &str {
    let start = text[..position].rfind('\n').map_or(0, |n| n + 1);
    let line = &text[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Sets `id` to `version`: the existing line changes, or a new one goes in alphabetical order,
/// as `dotnet add package` does.
pub fn set_version(text: &str, id: &str, version: &str) -> Result<String, roxmltree::Error> {
    let document = Document::parse(text)?;
    let root = document.root_element();
    let items: Vec<Node> =
        elements(root).filter(|e| e.tag_name().name() == "PackageVersion").collect();
    let include = |e: &Node| e.attribute("Include").unwrap_or_default().to_lowercase();
    if let Some(found) = items.iter().find(|e| include(e) == id.to_lowercase()) {
        return Ok(match found.attribute_node("Version") {
            Some(attribute) => replace(text, attribute.range_value(), version),
            None => {
                let end = found.range().start + "<PackageVersion".len();
                replace(text, end..end, &format!(" Version=\"{version}\""))
            }
        });
    }
    let line = format!("<PackageVersion Include=\"{id}\" Version=\"{version}\" />");
    if let Some(next) = items.iter().find(|e| include(e) > id.to_lowercase()) {
        let start = next.range().start;
        let indent = indent_at(text, start).to_owned();
        return Ok(replace(text, start..start, &format!("{line}\n{indent}")));
    }
    if let Some(last) = items.last() {
        let end = last.range().end;
        let indent = indent_at(text, last.range().start).to_owned();
        return Ok(replace(text, end..end, &format!("\n{indent}{line}")));
    }
    let close = root.range().end - "</Project>".len();
    let group = format!("  <ItemGroup>\n    {line}\n  </ItemGroup>\n");
    Ok(replace(text, close..close, &group))
}

/// Takes `id` out of the file.
pub fn remove_version(text: &str, id: &str) -> Result<String, roxmltree::Error> {
    let document = Document::parse(text)?;
    let found = elements(document.root_element()).find(|e| {
        e.tag_name().name() == "PackageVersion"
            && e.attribute("Include").is_some_and(|i| i.eq_ignore_ascii_case(id))
    });
    let Some(found) = found else { return Ok(text.to_owned()) };
    let range = found.range();
    let start = text[..range.start].rfind('\n').unwrap_or(range.start);
    let only_spaces = text[start..range.start].trim().is_empty();
    Ok(replace(text, if only_spaces { start..range.end } else { range }, ""))
}

/// The new `Directory.Packages.props` of "Converter para gerenciamento central".
pub fn new_file(versions: &BTreeMap<String, String>) -> String {
    let mut text = String::from(
        "<Project>\n  <PropertyGroup>\n    <ManagePackageVersionsCentrally>true</ManagePackageVersionsCentrally>\n  </PropertyGroup>\n  <ItemGroup>\n",
    );
    let mut sorted: Vec<_> = versions.iter().collect();
    sorted.sort_by_key(|(id, _)| id.to_lowercase());
    for (id, version) in sorted {
        text.push_str(&format!("    <PackageVersion Include=\"{id}\" Version=\"{version}\" />\n"));
    }
    text.push_str("  </ItemGroup>\n</Project>\n");
    text
}

/// A project under central management: `Version` leaves its `PackageReference`s, other
/// attributes stay. Returns the versions taken out.
pub fn strip_versions(text: &str) -> Result<(String, Vec<(String, String)>), roxmltree::Error> {
    let document = Document::parse(text)?;
    let mut removed = Vec::new();
    let mut ranges = Vec::new();
    for item in
        elements(document.root_element()).filter(|e| e.tag_name().name() == "PackageReference")
    {
        let (Some(id), Some(attribute)) =
            (item.attribute("Include"), item.attribute_node("Version"))
        else {
            continue;
        };
        removed.push((id.to_owned(), attribute.value().to_owned()));
        let range = attribute.range();
        // The space before the attribute goes too.
        let start = text[..range.start].trim_end_matches([' ', '\t']).len();
        ranges.push(start..range.end);
    }
    let mut text = text.to_owned();
    for range in ranges.into_iter().rev() {
        text = replace(&text, range, "");
    }
    Ok((text, removed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROPS: &str = "<Project>\n  <PropertyGroup>\n    <ManagePackageVersionsCentrally>true</ManagePackageVersionsCentrally>\n  </PropertyGroup>\n  <ItemGroup>\n    <PackageVersion Include=\"Newtonsoft.Json\" Version=\"13.0.3\" />\n    <PackageVersion Include=\"xunit\" Version=\"2.9.2\" />\n  </ItemGroup>\n</Project>\n";

    #[test]
    fn reads_the_versions_when_enabled() {
        let central = CentralPackages::parse(Path::new("/s/x"), PROPS).unwrap().unwrap();
        assert_eq!(central.versions.len(), 2);
        assert_eq!(central.version_of("XUNIT"), Some("2.9.2"));
        assert!(!central.transitive_pinning);
        let off = PROPS.replace(">true<", ">false<");
        assert!(CentralPackages::parse(Path::new("/s/x"), &off).unwrap().is_none());
    }

    #[test]
    fn new_versions_go_in_alphabetical_order() {
        let text = set_version(PROPS, "Serilog", "4.1.0").unwrap();
        let serilog = text.find("Serilog").unwrap();
        assert!(
            text.find("Newtonsoft").unwrap() < serilog && serilog < text.find("xunit").unwrap()
        );
        assert!(text.contains("    <PackageVersion Include=\"Serilog\" Version=\"4.1.0\" />\n    <PackageVersion Include=\"xunit\""));
        let text = set_version(&text, "Zeta", "1.0.0").unwrap();
        assert!(text.contains("\"2.9.2\" />\n    <PackageVersion Include=\"Zeta\" Version=\"1.0.0\" />\n  </ItemGroup>"));
        let updated = set_version(PROPS, "xunit", "2.9.3").unwrap();
        assert_eq!(updated, PROPS.replace("2.9.2", "2.9.3"));
        assert_eq!(
            remove_version(&text, "Zeta").unwrap(),
            set_version(PROPS, "Serilog", "4.1.0").unwrap()
        );
    }

    #[test]
    fn a_file_without_items_gets_a_group() {
        let empty = "<Project>\n  <PropertyGroup>\n    <ManagePackageVersionsCentrally>true</ManagePackageVersionsCentrally>\n  </PropertyGroup>\n</Project>\n";
        let text = set_version(empty, "A", "1.0").unwrap();
        assert!(text.ends_with("  <ItemGroup>\n    <PackageVersion Include=\"A\" Version=\"1.0\" />\n  </ItemGroup>\n</Project>\n"));
    }

    #[test]
    fn conversion_writes_the_file_and_strips_the_projects() {
        let project = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <ItemGroup>\n    <PackageReference Include=\"xunit\" Version=\"2.9.2\" />\n    <PackageReference Include=\"Coverlet\" Version=\"6.0.0\" PrivateAssets=\"all\" />\n  </ItemGroup>\n</Project>\n";
        let (text, removed) = strip_versions(project).unwrap();
        assert!(text.contains("<PackageReference Include=\"xunit\" />"));
        assert!(text.contains("<PackageReference Include=\"Coverlet\" PrivateAssets=\"all\" />"));
        assert_eq!(removed[1], ("Coverlet".into(), "6.0.0".into()));
        let versions = removed.into_iter().collect();
        let props = new_file(&versions);
        let central = CentralPackages::parse(Path::new("/s/x"), &props).unwrap().unwrap();
        assert_eq!(central.versions, versions);
        assert!(props.find("Coverlet").unwrap() < props.find("xunit").unwrap());
    }
}

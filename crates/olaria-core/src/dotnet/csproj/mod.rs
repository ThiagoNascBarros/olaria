//! The project file (`.csproj`) as the properties screen sees it: read the values and change
//! them without touching the rest of the file.

mod catalog;
mod edit;
mod evaluate;
pub mod launch;
mod scope;
mod state;

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use roxmltree::{Document, Node};
use thiserror::Error;

pub use catalog::{
    CATALOG, Control, Page, PropertySpec, evaluated_names, sections, spec, validate,
};
pub use edit::{CsprojEdit, apply};
pub use evaluate::{Evaluated, Origin, build_props, evaluate, parse_output, with_origins};
pub use scope::{Found, Scope, combine, parse_condition};
pub use state::{
    PropertyState, configurations, per_config_edits, scope_label, search_score, states, usings,
};

use crate::support::fs::write_atomic;

#[derive(Debug, Error)]
pub enum CsprojError {
    #[error("O arquivo de projeto não é um XML válido: {0}")]
    Xml(String),
    #[error("O arquivo não tem o elemento <Project>.")]
    NotProject,
    #[error("A Olaria só edita os eventos de build PreBuild e PostBuild, não {0}.")]
    Target(String),
    #[error("Não foi possível ler ou gravar {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

/// One property element, in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    pub found: Found,
    pub value: String,
}

/// One item (`<Using Include="..." />`, `<PackageReference ... />`), unconditional groups only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: String,
    pub include: String,
    /// Attributes and child elements other than `Include`, in file order.
    pub metadata: Vec<(String, String)>,
}

/// A `<Target>` with an `<Exec>` (build events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildEvent {
    pub name: String,
    pub command: String,
}

/// What the screen reads from a project file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Csproj {
    pub properties: Vec<Property>,
    pub items: Vec<Item>,
    pub events: Vec<BuildEvent>,
}

pub(crate) fn parse_project(text: &str) -> Result<Document<'_>, CsprojError> {
    let document = Document::parse(text).map_err(|error| CsprojError::Xml(error.to_string()))?;
    if document.root_element().tag_name().name() != "Project" {
        return Err(CsprojError::NotProject);
    }
    Ok(document)
}

pub(crate) fn elements<'a, 'input>(
    node: Node<'a, 'input>,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(Node::is_element)
}

fn text_of(node: Node) -> String {
    node.children().filter(Node::is_text).filter_map(|text| text.text()).collect()
}

impl Csproj {
    pub fn parse(text: &str) -> Result<Self, CsprojError> {
        let document = parse_project(text)?;
        let root = document.root_element();
        let mut csproj = Csproj::default();
        for group in elements(root) {
            let condition = group.attribute("Condition");
            match group.tag_name().name() {
                "PropertyGroup" => {
                    for element in elements(group) {
                        csproj.properties.push(Property {
                            name: element.tag_name().name().to_owned(),
                            found: combine(condition, element.attribute("Condition")),
                            value: text_of(element),
                        });
                    }
                }
                "ItemGroup" if condition.is_none() => {
                    for element in elements(group) {
                        let Some(include) = element.attribute("Include") else { continue };
                        let attributes = element
                            .attributes()
                            .filter(|a| a.name() != "Include")
                            .map(|a| (a.name().to_owned(), a.value().to_owned()));
                        let children = elements(element)
                            .map(|child| (child.tag_name().name().to_owned(), text_of(child)));
                        csproj.items.push(Item {
                            kind: element.tag_name().name().to_owned(),
                            include: include.to_owned(),
                            metadata: attributes.chain(children).collect(),
                        });
                    }
                }
                "Target" => {
                    let exec = elements(group).find(|e| e.tag_name().name() == "Exec");
                    if let (Some(name), Some(exec)) = (group.attribute("Name"), exec) {
                        csproj.events.push(BuildEvent {
                            name: name.to_owned(),
                            command: exec.attribute("Command").unwrap_or_default().to_owned(),
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(csproj)
    }

    pub fn read(file: &Path) -> Result<Self, CsprojError> {
        let text = fs::read_to_string(file)
            .map_err(|source| CsprojError::Io { path: file.to_path_buf(), source })?;
        Self::parse(text.trim_start_matches('\u{feff}'))
    }

    /// The value MSBuild uses for `name` in `scope`: the last definition wins.
    pub fn value(&self, name: &str, scope: &Scope) -> Option<&str> {
        self.properties
            .iter()
            .rev()
            .find(|p| {
                p.name.eq_ignore_ascii_case(name)
                    && matches!(&p.found, Found::Scope(found) if found.same(scope))
            })
            .map(|p| p.value.as_str())
    }

    /// Every condition under which `name` is defined, without repeats, in file order.
    pub fn scopes_of(&self, name: &str) -> Vec<Found> {
        let mut scopes: Vec<Found> = Vec::new();
        for property in self.properties.iter().filter(|p| p.name.eq_ignore_ascii_case(name)) {
            let seen = scopes.iter().any(|known| match (known, &property.found) {
                (Found::Scope(a), Found::Scope(b)) => a.same(b),
                (a, b) => a == b,
            });
            if !seen {
                scopes.push(property.found.clone());
            }
        }
        scopes
    }

    /// The command of a build event (`PreBuild`, `PostBuild`).
    pub fn event(&self, name: &str) -> Option<&str> {
        let event = self.events.iter().find(|e| e.name.eq_ignore_ascii_case(name))?;
        Some(&event.command)
    }
}

/// Applies the edits to the file on disk, keeping a byte order mark and everything not touched.
pub fn edit_file(file: &Path, edits: &[CsprojEdit]) -> Result<(), CsprojError> {
    let io_error = |source| CsprojError::Io { path: file.to_path_buf(), source };
    let text = fs::read_to_string(file).map_err(io_error)?;
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(body) => ("\u{feff}", body),
        None => ("", text.as_str()),
    };
    let changed = apply(body, edits)?;
    if changed == body {
        return Ok(());
    }
    write_atomic(file, format!("{bom}{changed}").as_bytes()).map_err(io_error)
}

#[cfg(test)]
mod tests;

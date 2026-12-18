//! "Adicionar novo item": the models, their text and creating the files.

mod catalog;
mod render;

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use thiserror::Error;

pub use catalog::{
    Category, ItemTemplate, Requirement, TemplateId, TestFramework, available, catalog, groups,
    in_group, suggest_name, template, test_framework,
};
pub use render::{RenderContext, render};

use crate::{
    dotnet::namespaces::{is_reserved_word, namespace_for, to_identifier},
    editing::{document::LineEnding, editorconfig::EditorStyle},
    files::{FileNameError, validate_file_name},
};

#[derive(Debug, Error)]
pub enum ItemError {
    #[error(transparent)]
    Name(#[from] FileNameError),
    #[error("Esse nome é uma palavra reservada do C#.")]
    ReservedWord,
    #[error("Já existe {0} nesta pasta.")]
    Exists(String),
    #[error("Não foi possível criar {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

/// Where the item goes and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub template: TemplateId,
    /// As typed: may have folders (`Modelos/Pedido.cs`) and may lack the extension.
    pub name: String,
    pub folder: PathBuf,
    /// `.csproj` that gives the namespace, if the folder is inside a project.
    pub project: Option<PathBuf>,
    pub sdk_version: Option<String>,
}

/// What would be written: the folder of the files and each file with its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub folder: PathBuf,
    pub files: Vec<(PathBuf, String)>,
    /// Bytes go in front: the `.editorconfig` asks for `utf-8-bom`.
    pub bom: bool,
}

impl NewItem {
    /// Checks the name and renders the text, without touching the disk.
    pub fn plan(&self) -> Result<Plan, ItemError> {
        let template = catalog::template(self.template);
        let mut parts: Vec<&str> = self.name.trim_end_matches('/').split('/').collect();
        let typed = parts.pop().unwrap_or_default();
        for part in parts.iter().chain([&typed]) {
            validate_file_name(part)?;
        }
        let folder = parts.iter().fold(self.folder.clone(), |folder, part| folder.join(part));
        let file_name = with_extension(typed, template);
        let stem = file_name.strip_suffix(template.extension).unwrap_or_else(|| {
            Path::new(&file_name)
                .file_stem()
                .and_then(std::ffi::OsStr::to_str)
                .unwrap_or(&file_name)
        });
        let type_name = to_identifier(stem);
        let is_code = template.extension == ".cs" || template.id == TemplateId::RazorPage;
        if is_code && is_reserved_word(&type_name) {
            return Err(ItemError::ReservedWord);
        }
        let path = folder.join(&file_name);
        let style = EditorStyle::for_file(&path);
        let ctx = RenderContext {
            namespace: match &self.project {
                Some(project) => namespace_for(project, &folder),
                None => to_identifier(&type_name),
            },
            type_name,
            file_name: file_name.clone(),
            file_scoped: file_scoped(&path),
            indent: match style.use_tabs {
                true => "\t".into(),
                false => " ".repeat(style.indent),
            },
            newline: match style.line_ending {
                Some(LineEnding::CrLf) => "\r\n",
                _ => "\n",
            },
            test_framework: self.project.as_deref().map(test_framework).unwrap_or_default(),
            sdk_version: self.sdk_version.clone().unwrap_or_else(|| "10.0.100".into()),
        };
        // A name with another extension keeps it and gets an empty file, as in the VS quick add.
        let files = match file_name.ends_with(template.extension) {
            true => render(template, &ctx),
            false => vec![(file_name, String::new())],
        };
        let files = files.into_iter().map(|(name, text)| (folder.join(name), text)).collect();
        Ok(Plan { folder, files, bom: wants_bom(&path) })
    }

    /// Creates the files, and the missing folders of a name like `Modelos/Pedido.cs`.
    ///
    /// Nothing is left half done: if one file fails, the ones created are removed.
    pub fn create(&self) -> Result<Vec<PathBuf>, ItemError> {
        let plan = self.plan()?;
        if let Some((path, _)) = plan.files.iter().find(|(path, _)| path.exists()) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            return Err(ItemError::Exists(name));
        }
        let mut created_dirs = Vec::new();
        let mut missing = plan.folder.clone();
        while !missing.exists() {
            created_dirs.push(missing.clone());
            if !missing.pop() {
                break;
            }
        }
        let mut created_files = Vec::new();
        let result = (|| {
            for dir in created_dirs.iter().rev() {
                fs::create_dir(dir)
                    .map_err(|source| ItemError::Io { path: dir.clone(), source })?;
            }
            for (path, text) in &plan.files {
                let bytes = match plan.bom && !text.is_empty() {
                    true => [&b"\xEF\xBB\xBF"[..], text.as_bytes()].concat(),
                    false => text.as_bytes().to_vec(),
                };
                let io = |source| ItemError::Io { path: path.clone(), source };
                let write = |file: &mut fs::File| io::Write::write_all(file, &bytes);
                match fs::File::create_new(path) {
                    Ok(mut file) => {
                        created_files.push(path.clone());
                        write(&mut file).map_err(io)?;
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        return Err(ItemError::Exists(name.into_owned()));
                    }
                    Err(error) => return Err(io(error)),
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            for file in &created_files {
                fs::remove_file(file).ok();
            }
            for dir in &created_dirs {
                fs::remove_dir(dir).ok();
            }
            return Err(error);
        }
        Ok(plan.files.into_iter().map(|(path, _)| path).collect())
    }
}

/// Adds the model's extension when the name has none.
fn with_extension(typed: &str, template: &ItemTemplate) -> String {
    let has_extension = Path::new(typed).extension().is_some() && !typed.starts_with('.')
        || typed.ends_with(template.extension);
    match has_extension {
        true => typed.to_owned(),
        false => format!("{typed}{}", template.extension),
    }
}

/// `csharp_style_namespace_declarations` of the `.editorconfig`; file scoped without the rule.
fn file_scoped(path: &Path) -> bool {
    raw_property(path, "csharp_style_namespace_declarations")
        .is_none_or(|value| !value.starts_with("block_scoped"))
}

fn wants_bom(path: &Path) -> bool {
    raw_property(path, "charset").is_some_and(|value| value == "utf-8-bom")
}

fn raw_property(path: &Path, key: &str) -> Option<String> {
    let properties = ec4rs::properties_of(path).ok()?;
    let value = properties.get_raw_for_key(key).into_option()?.trim().to_lowercase();
    Some(value)
}

#[cfg(test)]
mod tests;

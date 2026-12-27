//! "Gerenciar Segredos do Usuário": the `secrets.json` of a project, outside its folder, as
//! `dotnet user-secrets` and Visual Studio keep it.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::csproj::{Csproj, CsprojEdit, CsprojError, Scope, edit_file};
use crate::support::fs::write_atomic;

#[derive(Debug, thiserror::Error)]
pub enum SecretsError {
    #[error(transparent)]
    Project(#[from] CsprojError),
    #[error("Não foi possível criar {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

/// `~/.microsoft/usersecrets/<id>/secrets.json`, where ASP.NET reads them in Development.
pub fn secrets_file(home: &Path, id: &str) -> PathBuf {
    home.join(".microsoft").join("usersecrets").join(id).join("secrets.json")
}

/// The `UserSecretsId` of the project, if it has one.
pub fn secrets_id(project: &Path) -> Result<Option<String>, CsprojError> {
    let csproj = Csproj::read(project)?;
    let id = csproj.value("UserSecretsId", &Scope::All).map(str::trim).filter(|id| !id.is_empty());
    Ok(id.map(str::to_owned))
}

fn new_id() -> String {
    let read = fs::read_to_string("/proc/sys/kernel/random/uuid");
    read.map(|id| id.trim().to_owned()).unwrap_or_else(|_| {
        let nanos = jiff::Timestamp::now().as_nanosecond();
        format!("{:032x}", nanos.unsigned_abs())
    })
}

/// The file to open: gives the project a `UserSecretsId` when it has none, as `dotnet
/// user-secrets init` does, and creates an empty `secrets.json`.
pub fn ensure(project: &Path, home: &Path) -> Result<PathBuf, SecretsError> {
    let id = match secrets_id(project)? {
        Some(id) => id,
        None => {
            let id = new_id();
            edit_file(project, &[CsprojEdit::set("UserSecretsId", Scope::All, &id)])?;
            id
        }
    };
    let file = secrets_file(home, &id);
    if !file.exists() {
        let io_error = |source| SecretsError::Io { path: file.clone(), source };
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder).map_err(io_error)?;
        }
        write_atomic(&file, b"{\n}\n").map_err(io_error)?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_the_project_an_id_and_creates_the_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Loja.Api.csproj");
        let text = "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <PropertyGroup>\n    \
                    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n</Project>\n";
        fs::write(&project, text).unwrap();
        let home = dir.path().join("home");
        assert_eq!(secrets_id(&project).unwrap(), None);

        let file = ensure(&project, &home).unwrap();
        let id = secrets_id(&project).unwrap().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(file, home.join(format!(".microsoft/usersecrets/{id}/secrets.json")));
        assert_eq!(fs::read_to_string(&file).unwrap(), "{\n}\n");
        let csproj = fs::read_to_string(&project).unwrap();
        assert!(csproj.contains(&format!("    <UserSecretsId>{id}</UserSecretsId>\n")), "{csproj}");

        // What was typed stays; the id does not change.
        fs::write(&file, "{ \"Senha\": \"123\" }").unwrap();
        assert_eq!(ensure(&project, &home).unwrap(), file);
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ \"Senha\": \"123\" }");
        assert_eq!(secrets_id(&project).unwrap().unwrap(), id);
    }
}

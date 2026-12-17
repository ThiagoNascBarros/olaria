//! Project creation: validation, expected layout and generation with `dotnet`.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use crate::dotnet::{Dotnet, DotnetError};

const MAX_NAME: usize = 100;
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("Digite um nome.")]
    Empty,
    #[error("Comece com uma letra e use só letras, números, ponto, hífen ou sublinhado.")]
    InvalidCharacters,
    #[error("Use no máximo {MAX_NAME} caracteres.")]
    TooLong,
    #[error("Este nome é reservado pelo Windows e impediria abrir o projeto lá.")]
    Reserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LocationError {
    #[error("Digite um caminho que comece com / ou ~.")]
    NotAbsolute,
    #[error("Já existe um arquivo neste caminho.")]
    NotADirectory,
}

/// Validates the name of a project or solution.
pub fn validate_name(name: &str) -> Result<(), NameError> {
    if name.trim().is_empty() {
        return Err(NameError::Empty);
    }
    if name.chars().count() > MAX_NAME {
        return Err(NameError::TooLong);
    }
    let mut chars = name.chars();
    let starts_well = chars.next().is_some_and(|c| c.is_alphabetic() || c == '_');
    let rest_is_valid = chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if !starts_well || !rest_is_valid || name.ends_with('.') || name.contains("..") {
        return Err(NameError::InvalidCharacters);
    }
    let stem = name.split('.').next().unwrap_or(name);
    if RESERVED.contains(&stem.to_lowercase().as_str()) {
        return Err(NameError::Reserved);
    }
    Ok(())
}

/// Converts the text of the "Local" field into an absolute path, expanding `~`.
pub fn parse_location(text: &str, home: &Path) -> Result<PathBuf, LocationError> {
    let text = text.trim();
    let path = if text == "~" {
        home.to_path_buf()
    } else if let Some(rest) = text.strip_prefix("~/") {
        home.join(rest.trim_start_matches('/'))
    } else {
        PathBuf::from(text)
    };
    if !path.is_absolute() {
        return Err(LocationError::NotAbsolute);
    }
    // The nearest existing ancestor must be a folder so the rest can be created.
    match path.ancestors().find_map(|p| fs::metadata(p).ok()) {
        Some(metadata) if !metadata.is_dir() => Err(LocationError::NotADirectory),
        _ => Ok(path),
    }
}

/// What the user asked for on the "Criar um projeto" screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProject {
    pub name: String,
    pub location: PathBuf,
    /// `None` puts the solution and the project in the same folder, named after the project.
    pub solution: Option<String>,
    pub use_program_main: bool,
    pub aot: bool,
}

/// Paths that will be created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub root: PathBuf,
    pub solution_file: PathBuf,
    pub project_dir: PathBuf,
    pub project_file: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    #[error(transparent)]
    Name(#[from] NameError),
    #[error("Já existe algo em {}. Escolha outro nome ou local.", .0.display())]
    AlreadyExists(PathBuf),
    #[error("Não foi possível gravar em {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Dotnet(#[from] DotnetError),
}

impl NewProject {
    pub fn solution_name(&self) -> &str {
        self.solution.as_deref().unwrap_or(&self.name)
    }

    pub fn layout(&self) -> Layout {
        self.layout_in(&self.location.join(self.solution_name()))
    }

    fn layout_in(&self, root: &Path) -> Layout {
        let project_dir = match self.solution {
            Some(_) => root.join(&self.name),
            None => root.to_path_buf(),
        };
        Layout {
            solution_file: root.join(format!("{}.slnx", self.solution_name())),
            project_file: project_dir.join(format!("{}.csproj", self.name)),
            project_dir,
            root: root.to_path_buf(),
        }
    }

    /// Generates the solution and the project and returns the created paths.
    ///
    /// Everything is built in a temporary folder next to the destination and renamed at the end.
    /// If something fails midway, nothing is left on disk.
    pub fn create(
        &self,
        dotnet: &Dotnet,
        on_line: &(dyn Fn(String) + Sync),
    ) -> Result<Layout, CreateError> {
        validate_name(&self.name)?;
        validate_name(self.solution_name())?;

        let target = self.layout();
        let io_error = |path: &Path| {
            let path = path.to_path_buf();
            move |source| CreateError::Io { path, source }
        };
        if fs::symlink_metadata(&target.root).is_ok() {
            return Err(CreateError::AlreadyExists(target.root));
        }
        // Before creating any folder: without the SDK there is nothing to do.
        let existing = self.location.ancestors().find(|path| path.is_dir());
        let framework = dotnet.sdk_version(existing.unwrap_or(Path::new("/")))?.framework();

        fs::create_dir_all(&self.location).map_err(io_error(&self.location))?;
        let staging = tempfile::Builder::new()
            .prefix(".olaria-")
            .tempdir_in(&self.location)
            .map_err(io_error(&self.location))?;
        let temp = self.layout_in(&staging.path().join(self.solution_name()));
        fs::create_dir(&temp.root).map_err(io_error(&temp.root))?;

        // Paths relative to the temporary folder: the output shown to the user omits its name.
        let project_dir = if self.solution.is_some() { self.name.as_str() } else { "." };

        let mut new_solution = args(&["new", "sln", "--format", "slnx", "--name"]);
        new_solution.push(self.solution_name().into());
        new_solution.extend(["--output".into(), ".".into()]);
        dotnet.run(&new_solution, &temp.root, on_line)?;

        let mut new_project = args(&["new", "console", "--language", "C#", "--no-restore"]);
        new_project.extend(["--framework".into(), framework.into()]);
        new_project.extend(["--name".into(), self.name.clone().into()]);
        new_project.extend(["--output".into(), project_dir.into()]);
        if self.use_program_main {
            new_project.push("--use-program-main".into());
        }
        if self.aot {
            new_project.push("--aot".into());
        }
        dotnet.run(&new_project, &temp.root, on_line)?;

        let mut add = args(&["sln"]);
        add.push(format!("{}.slnx", self.solution_name()).into());
        add.push("add".into());
        add.push(PathBuf::from(project_dir).join(format!("{}.csproj", self.name)).into());
        dotnet.run(&add, &temp.root, on_line)?;

        // `rename` would accept an empty folder created by another program in the meantime, which
        // is harmless; with contents, it fails and nothing is overwritten.
        fs::rename(&temp.root, &target.root).map_err(io_error(&target.root))?;
        Ok(target)
    }
}

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(solution: Option<&str>) -> NewProject {
        NewProject {
            name: "App".into(),
            location: "/tmp/x".into(),
            solution: solution.map(Into::into),
            use_program_main: false,
            aot: false,
        }
    }

    #[test]
    fn validate_name_accepts_dotnet_style_names() {
        for name in ["App", "_app", "Café.Cli", "Loja.Api-2", "A1"] {
            assert_eq!(validate_name(name), Ok(()), "{name}");
        }
    }

    #[test]
    fn validate_name_rejects_names_unsafe_as_path_or_argument() {
        use NameError::*;
        let cases = [
            ("", Empty),
            ("   ", Empty),
            ("1App", InvalidCharacters),
            ("-n", InvalidCharacters),
            ("a/b", InvalidCharacters),
            ("a..b", InvalidCharacters),
            ("App.", InvalidCharacters),
            ("a b", InvalidCharacters),
            ("Con", Reserved),
            ("nul.txt", Reserved),
        ];
        for (name, expected) in cases {
            assert_eq!(validate_name(name), Err(expected), "{name:?}");
        }
        assert_eq!(validate_name(&"a".repeat(101)), Err(TooLong));
    }

    #[test]
    fn parse_location_expands_home() {
        let home = Path::new("/home/ana");
        assert_eq!(parse_location("~", home), Ok("/home/ana".into()));
        assert_eq!(parse_location(" ~/dev ", home), Ok("/home/ana/dev".into()));
        assert_eq!(parse_location("/srv/x", home), Ok("/srv/x".into()));
    }

    #[test]
    fn parse_location_rejects_relative_and_file_paths() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let inside_file = file.path().join("sub");
        let home = Path::new("/home/ana");
        assert_eq!(parse_location("dev", home), Err(LocationError::NotAbsolute));
        assert_eq!(parse_location("", home), Err(LocationError::NotAbsolute));
        assert_eq!(
            parse_location(inside_file.to_str().unwrap(), home),
            Err(LocationError::NotADirectory)
        );
    }

    #[test]
    fn layout_nests_project_inside_solution() {
        let layout = sample(Some("Sol")).layout();
        assert_eq!(layout.solution_file, Path::new("/tmp/x/Sol/Sol.slnx"));
        assert_eq!(layout.project_file, Path::new("/tmp/x/Sol/App/App.csproj"));
    }

    #[test]
    fn layout_shares_folder_without_solution_name() {
        let layout = sample(None).layout();
        assert_eq!(layout.solution_file, Path::new("/tmp/x/App/App.slnx"));
        assert_eq!(layout.project_file, Path::new("/tmp/x/App/App.csproj"));
    }
}

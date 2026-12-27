//! What "Adicionar › Suporte ao Docker" and "Suporte do Orquestrador de Contêineres" write, with
//! the same text Visual Studio 2026 writes for .NET 10.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

use crate::dotnet::csproj::{
    CsprojEdit, Scope, edit_file,
    launch::{Profile, read_profiles, save_profile},
};

/// Name of the profile that runs the project in a container.
pub const PROFILE: &str = "Container (Dockerfile)";

/// The project getting Docker support, and the folder `docker build` sees (the solution's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerTarget {
    pub project: PathBuf,
    pub context: PathBuf,
    pub is_web: bool,
}

/// Image and container name: the project's name in lower case, as Visual Studio does.
pub fn image_name(project: &Path) -> String {
    let stem = project.file_stem().unwrap_or_default().to_string_lossy();
    stem.to_lowercase()
        .replace(|letter: char| !letter.is_ascii_alphanumeric() && letter != '.', "-")
}

/// `a/b/../c` → `a/c`, without touching the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut parts = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                parts.pop();
            }
            Component::CurDir => {}
            other => parts.push(other),
        }
    }
    parts
}

/// The image tag for the project's `TargetFramework` (`net9.0` → `9.0`), as Visual Studio picks
/// it. With several frameworks, the first one; without a readable one, `10.0`.
pub fn image_version(project_text: &str) -> String {
    let document = roxmltree::Document::parse(project_text).ok();
    let framework = document.as_ref().and_then(|document| {
        let node = document.descendants().find(|node| {
            node.has_tag_name("TargetFramework") || node.has_tag_name("TargetFrameworks")
        })?;
        node.text().map(|text| text.split(';').next().unwrap_or_default().trim().to_owned())
    });
    let version = framework
        .as_deref()
        .and_then(|it| it.strip_prefix("net"))
        .map(|it| it.split('-').next().unwrap_or_default());
    match version {
        Some(version)
            if version.contains('.') && version.chars().all(|c| c.is_ascii_digit() || c == '.') =>
        {
            version.to_owned()
        }
        _ => "10.0".to_owned(),
    }
}

/// Projects referenced by the project, directly or not, as absolute paths.
pub fn references(project: &Path) -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    let mut pending = vec![project.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(text) = fs::read_to_string(&current) else { continue };
        let Ok(document) = roxmltree::Document::parse(&text) else { continue };
        let folder = current.parent().unwrap_or(&current);
        let includes = document
            .descendants()
            .filter(|node| node.has_tag_name("ProjectReference"))
            .filter_map(|node| node.attribute("Include"));
        for include in includes {
            let path = normalize(&folder.join(include.replace('\\', "/")));
            if found.insert(path.clone()) {
                pending.push(path);
            }
        }
    }
    found.into_iter().collect()
}

/// The folder `docker build` sees: the project's `DockerfileContext`, or `fallback`.
pub fn context_of(project: &Path, fallback: &Path) -> PathBuf {
    let folder = project.parent().unwrap_or(project);
    let text = fs::read_to_string(project).unwrap_or_default();
    let found = roxmltree::Document::parse(&text).ok().and_then(|document| {
        let node = document.descendants().find(|node| node.has_tag_name("DockerfileContext"))?;
        node.text().map(|text| normalize(&folder.join(text.trim().replace('\\', "/"))))
    });
    found.unwrap_or_else(|| fallback.to_path_buf())
}

/// Path relative to the context, with `/`; the context itself is `.`.
fn relative(path: &Path, context: &Path) -> String {
    let inside = path.strip_prefix(context).unwrap_or(path);
    match inside.as_os_str().is_empty() {
        true => ".".to_owned(),
        false => inside.to_string_lossy().replace('\\', "/"),
    }
}

/// Destination folder of a `COPY`: `.` stays as is, as Visual Studio writes it.
fn destination(folder: &str) -> String {
    match folder {
        "." => ".".to_owned(),
        _ => format!("{folder}/"),
    }
}

impl DockerTarget {
    pub fn name(&self) -> String {
        self.project.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn folder(&self) -> &Path {
        self.project.parent().unwrap_or(&self.project)
    }

    pub fn dockerfile(&self) -> PathBuf {
        self.folder().join("Dockerfile")
    }

    /// The `Dockerfile` text: `base` is the image the program runs on, which is also what
    /// running and debugging from Olaria use, with the build output mounted in `/app`.
    pub fn dockerfile_text(&self, references: &[PathBuf]) -> String {
        let name = self.name();
        let version = image_version(&fs::read_to_string(&self.project).unwrap_or_default());
        let project = relative(&self.project, &self.context);
        let folder = relative(self.folder(), &self.context);
        let (runtime, ports) = match self.is_web {
            true => ("aspnet", "EXPOSE 8080\nEXPOSE 8081\n"),
            false => ("runtime", ""),
        };
        let mut copies = format!("COPY [\"{project}\", \"{}\"]\n", destination(&folder));
        for reference in references {
            let file = relative(reference, &self.context);
            let parent =
                destination(&relative(reference.parent().unwrap_or(reference), &self.context));
            copies.push_str(&format!("COPY [\"{file}\", \"{parent}\"]\n"));
        }
        format!(
            "# Consulte https://aka.ms/customizecontainer para saber como personalizar seu contêiner de depuração e\n\
             # como o Visual Studio usa este Dockerfile para compilar suas imagens para uma depuração mais rápida.\n\
             \n\
             # Esta fase é usada ao executar pela Olaria no modo rápido (padrão para a configuração Debug)\n\
             FROM mcr.microsoft.com/dotnet/{runtime}:{version} AS base\n\
             USER $APP_UID\n\
             WORKDIR /app\n\
             {ports}\
             \n\
             \n\
             # Esta fase é usada para compilar o projeto de serviço\n\
             FROM mcr.microsoft.com/dotnet/sdk:{version} AS build\n\
             ARG BUILD_CONFIGURATION=Release\n\
             WORKDIR /src\n\
             {copies}\
             RUN dotnet restore \"./{project}\"\n\
             COPY . .\n\
             WORKDIR \"/src/{folder}\"\n\
             RUN dotnet build \"./{name}.csproj\" -c $BUILD_CONFIGURATION -o /app/build\n\
             \n\
             # Esta fase é usada para publicar o projeto de serviço a ser copiado para a fase final\n\
             FROM build AS publish\n\
             ARG BUILD_CONFIGURATION=Release\n\
             RUN dotnet publish \"./{name}.csproj\" -c $BUILD_CONFIGURATION -o /app/publish /p:UseAppHost=false\n\
             \n\
             # Esta fase é usada na produção ou quando executada no modo normal (padrão quando não está usando a configuração Debug)\n\
             FROM base AS final\n\
             WORKDIR /app\n\
             COPY --from=publish /app/publish .\n\
             ENTRYPOINT [\"dotnet\", \"{name}.dll\"]\n"
        )
    }

    /// The `DockerfileContext` property: the context seen from the project.
    fn context_from_project(&self) -> String {
        let depth =
            self.folder().strip_prefix(&self.context).map_or(0, |it| it.components().count());
        match depth {
            0 => ".".to_owned(),
            _ => vec![".."; depth].join("/"),
        }
    }

    /// Writes `Dockerfile`, `.dockerignore`, the project properties and the profile. Files that
    /// already exist stay as they are. Returns the files created.
    pub fn add_support(&self) -> io::Result<Vec<PathBuf>> {
        let mut created = Vec::new();
        let dockerfile = self.dockerfile();
        if !dockerfile.exists() {
            fs::write(&dockerfile, self.dockerfile_text(&references(&self.project)))?;
            created.push(dockerfile);
        }
        let ignore = self.context.join(".dockerignore");
        if !ignore.exists() {
            fs::write(&ignore, DOCKERIGNORE)?;
            created.push(ignore);
        }
        let edits = [
            CsprojEdit::set("DockerDefaultTargetOS", Scope::All, "Linux"),
            CsprojEdit::set("DockerfileContext", Scope::All, &self.context_from_project()),
        ];
        edit_file(&self.project, &edits).map_err(|error| io::Error::other(error.to_string()))?;
        let has_profile = read_profiles(&self.project)
            .map_err(|error| io::Error::other(error.to_string()))?
            .iter()
            .any(|profile| profile.name == PROFILE);
        if !has_profile {
            save_profile(&self.project, None, &container_profile(self.is_web))
                .map_err(|error| io::Error::other(error.to_string()))?;
        }
        Ok(created)
    }

    /// Writes `docker-compose.yml` in the context, or adds the service to the one there.
    pub fn add_orchestration(&self) -> io::Result<PathBuf> {
        if !self.dockerfile().exists() {
            self.add_support()?;
        }
        let file = self.context.join("docker-compose.yml");
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let dockerfile = relative(&self.dockerfile(), &self.context);
        fs::write(&file, add_service(&text, &image_name(&self.project), &dockerfile))?;
        Ok(file)
    }
}

/// The profile Visual Studio adds. HTTPS stays out: the container has no certificate.
pub fn container_profile(is_web: bool) -> Profile {
    let environment = match is_web {
        true => vec![("ASPNETCORE_HTTP_PORTS".to_owned(), "8080".to_owned())],
        false => Vec::new(),
    };
    Profile {
        name: PROFILE.to_owned(),
        command_name: "Docker".to_owned(),
        launch_browser: is_web,
        launch_url: if is_web {
            "{Scheme}://{ServiceHost}:{ServicePort}".to_owned()
        } else {
            String::new()
        },
        environment,
        ..Profile::default()
    }
}

/// Adds a service to a compose file, unless it is there.
pub fn add_service(text: &str, service: &str, dockerfile: &str) -> String {
    let entry = format!(
        "  {service}:\n    image: ${{DOCKER_REGISTRY-}}{image}\n    build:\n      context: .\n      dockerfile: {dockerfile}\n",
        image = service.replace('.', "")
    );
    if text.trim().is_empty() {
        return format!("services:\n{entry}");
    }
    if text.lines().any(|line| line.trim_end() == format!("  {service}:")) {
        return text.to_owned();
    }
    let mut lines: Vec<&str> = text.lines().collect();
    let Some(start) = lines.iter().position(|line| line.trim_end() == "services:") else {
        let separator = if text.ends_with('\n') { "" } else { "\n" };
        return format!("{text}{separator}services:\n{entry}");
    };
    // The service goes at the end of the `services:` block.
    let end = lines[start + 1..]
        .iter()
        .position(|line| !line.is_empty() && !line.starts_with(' ') && !line.starts_with('#'))
        .map_or(lines.len(), |offset| start + 1 + offset);
    // Blank lines between blocks stay between blocks.
    let mut end = end;
    while end > start + 1 && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    let entry = entry.trim_end().to_owned();
    lines.insert(end, &entry);
    let mut joined = lines.join("\n");
    joined.push('\n');
    joined
}

/// The `.dockerignore` Visual Studio writes.
pub const DOCKERIGNORE: &str = "**/.classpath
**/.dockerignore
**/.env
**/.git
**/.gitignore
**/.project
**/.settings
**/.toolstarget
**/.vs
**/.vscode
**/*.*proj.user
**/*.dbmdl
**/*.jfm
**/azds.yaml
**/bin
**/charts
**/docker-compose*
**/Dockerfile*
**/node_modules
**/npm-debug.log
**/obj
**/secrets.dev.yaml
**/values.dev.yaml
LICENSE
README.md
!**/.gitignore
!.git/HEAD
!.git/config
!.git/packed-refs
!.git/refs/heads/**
";

#[cfg(test)]
mod tests {
    use super::*;

    fn target(root: &Path, is_web: bool) -> DockerTarget {
        DockerTarget {
            project: root.join("Loja.Api/Loja.Api.csproj"),
            context: root.to_path_buf(),
            is_web,
        }
    }

    #[test]
    fn the_image_follows_the_target_framework() {
        let project =
            |tfm: &str| format!("<Project><PropertyGroup>{tfm}</PropertyGroup></Project>");
        assert_eq!(image_version(&project("<TargetFramework>net9.0</TargetFramework>")), "9.0");
        assert_eq!(
            image_version(&project("<TargetFrameworks>net11.0;net10.0</TargetFrameworks>")),
            "11.0"
        );
        assert_eq!(
            image_version(&project("<TargetFramework>net10.0-windows</TargetFramework>")),
            "10.0"
        );
        assert_eq!(
            image_version(&project("<TargetFramework>netstandard2.0</TargetFramework>")),
            "10.0"
        );
        assert_eq!(image_version(""), "10.0");
    }

    #[test]
    fn names_are_lower_case() {
        assert_eq!(image_name(Path::new("/s/Loja.Api/Loja.Api.csproj")), "loja.api");
        assert_eq!(image_name(Path::new("/s/Meu App.csproj")), "meu-app");
    }

    #[test]
    fn dockerfile_copies_the_project_and_its_references() {
        let root = Path::new("/s");
        let text = target(root, true).dockerfile_text(&[root.join("Loja/Loja.csproj")]);
        assert!(text.contains("FROM mcr.microsoft.com/dotnet/aspnet:10.0 AS base\n"));
        assert!(text.contains("EXPOSE 8080\nEXPOSE 8081\n"));
        assert!(text.contains("COPY [\"Loja.Api/Loja.Api.csproj\", \"Loja.Api/\"]\nCOPY [\"Loja/Loja.csproj\", \"Loja/\"]\n"));
        assert!(text.contains("RUN dotnet restore \"./Loja.Api/Loja.Api.csproj\"\n"));
        assert!(text.contains("WORKDIR \"/src/Loja.Api\"\n"));
        assert!(text.ends_with("ENTRYPOINT [\"dotnet\", \"Loja.Api.dll\"]\n"));
        let console = target(root, false).dockerfile_text(&[]);
        assert!(console.contains("dotnet/runtime:10.0 AS base") && !console.contains("EXPOSE"));
    }

    #[test]
    fn a_project_in_the_context_folder_copies_to_dot() {
        let target = DockerTarget {
            project: "/s/Loja.Api.csproj".into(),
            context: "/s".into(),
            is_web: true,
        };
        let text = target.dockerfile_text(&[]);
        assert!(text.contains("COPY [\"Loja.Api.csproj\", \".\"]\n"), "{text}");
        assert!(text.contains("WORKDIR \"/src/.\"\n"), "{text}");
    }

    #[test]
    fn support_writes_files_properties_and_profile_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("Loja.Api")).unwrap();
        fs::create_dir_all(root.join("Loja")).unwrap();
        fs::write(root.join("Loja/Loja.csproj"), "<Project Sdk=\"Microsoft.NET.Sdk\"></Project>")
            .unwrap();
        fs::write(
            root.join("Loja.Api/Loja.Api.csproj"),
            "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <PropertyGroup>\n    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n  <ItemGroup>\n    <ProjectReference Include=\"..\\Loja\\Loja.csproj\" />\n  </ItemGroup>\n</Project>\n",
        )
        .unwrap();
        let target = target(root, true);
        let created = target.add_support().unwrap();
        assert_eq!(created, [root.join("Loja.Api/Dockerfile"), root.join(".dockerignore")]);
        let dockerfile = fs::read_to_string(root.join("Loja.Api/Dockerfile")).unwrap();
        assert!(dockerfile.contains("COPY [\"Loja/Loja.csproj\", \"Loja/\"]"));
        let project = fs::read_to_string(&target.project).unwrap();
        assert!(
            project.contains("<DockerDefaultTargetOS>Linux</DockerDefaultTargetOS>"),
            "{project}"
        );
        assert!(project.contains("<DockerfileContext>..</DockerfileContext>"), "{project}");
        let profiles = read_profiles(&target.project).unwrap();
        assert_eq!(profiles[0].name, PROFILE);
        assert_eq!(profiles[0].command_name, "Docker");
        assert!(target.add_support().unwrap().is_empty());
        assert_eq!(context_of(&target.project, Path::new("/outra")), root);
        assert_eq!(read_profiles(&target.project).unwrap().len(), 1);

        let compose = target.add_orchestration().unwrap();
        let text = fs::read_to_string(&compose).unwrap();
        assert_eq!(
            text,
            "services:\n  loja.api:\n    image: ${DOCKER_REGISTRY-}lojaapi\n    build:\n      context: .\n      dockerfile: Loja.Api/Dockerfile\n"
        );
        target.add_orchestration().unwrap();
        assert_eq!(fs::read_to_string(&compose).unwrap(), text);
    }

    #[test]
    fn services_join_the_existing_block() {
        let text = "services:\n  db:\n    image: postgres\n\nvolumes:\n  dados:\n";
        let joined = add_service(text, "loja.api", "Loja.Api/Dockerfile");
        assert_eq!(
            joined,
            "services:\n  db:\n    image: postgres\n  loja.api:\n    image: ${DOCKER_REGISTRY-}lojaapi\n    build:\n      context: .\n      dockerfile: Loja.Api/Dockerfile\n\nvolumes:\n  dados:\n"
        );
    }
}

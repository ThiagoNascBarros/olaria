//! Where the template packages are and how to read them.
//!
//! The SDK keeps them in `<dotnet root>/templates/<version>/*.nupkg`; `dotnet new install` puts
//! them in `~/.templateengine/packages`. Each package is a ZIP, and each folder in it with a
//! `.template.config/template.json` is one template.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::{
    Template, TemplateSource, catalog,
    manifest::{self, ManifestFiles},
};
use crate::dotnet::{Dotnet, DotnetError, SdkVersion};

/// A manifest bigger than this is not a real template and is skipped.
const MAX_MANIFEST: u64 = 4 * 1024 * 1024;

/// A package to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub path: PathBuf,
    pub source: TemplateSource,
}

/// The folder of the SDK templates: the one of the same major version, the highest if there are
/// several. The folder follows the runtime (`10.0.16`), not the SDK (`10.0.116`).
pub fn sdk_templates_dir(dotnet_root: &Path, sdk: &SdkVersion) -> Option<PathBuf> {
    let entries = fs::read_dir(dotnet_root.join("templates")).ok()?;
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version = version_key(&name)?;
            (version.first() == Some(&u64::from(sdk.major))).then_some((version, entry.path()))
        })
        .max_by(|(left, _), (right, _)| left.cmp(right))
        .map(|(_, path)| path)
}

fn version_key(name: &str) -> Option<Vec<u64>> {
    let core = name.split(['-', '+']).next()?;
    core.split('.').map(|part| part.parse().ok()).collect()
}

/// The `dotnet` root, following the link `/usr/bin/dotnet` → `/usr/lib/dotnet/dotnet`.
pub fn dotnet_root(program: &Path) -> Option<PathBuf> {
    let real = program.canonicalize().ok()?;
    real.parent().map(Path::to_path_buf)
}

/// Folder of the packages installed by the user.
pub fn installed_dir(home: &Path) -> PathBuf {
    home.join(".templateengine/packages")
}

/// The packages of the SDK folder and of the user folder.
pub fn packages(sdk_dir: Option<&Path>, installed: &Path) -> Vec<Package> {
    let mut found = Vec::new();
    let mut add = |dir: &Path, source: &dyn Fn(&Path) -> TemplateSource| {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("nupkg")))
            .collect();
        paths.sort();
        found.extend(paths.into_iter().map(|path| Package { source: source(&path), path }));
    };
    if let Some(dir) = sdk_dir {
        let version = dir.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("").to_owned();
        add(dir, &|_| TemplateSource::Sdk(version.clone()));
    }
    add(installed, &|path| TemplateSource::Installed(path.to_path_buf()));
    found
}

/// Modification time of the folders, to know when the catalog must be read again.
pub fn stamp(dirs: &[&Path]) -> Vec<Option<SystemTime>> {
    dirs.iter().map(|dir| fs::metadata(dir).and_then(|meta| meta.modified()).ok()).collect()
}

/// Every template in a package. A broken template is skipped; a broken package gives an error.
pub fn read_package(package: &Package) -> io::Result<Vec<Template>> {
    let file = fs::File::open(&package.path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(io::Error::other)?;
    let names: Vec<String> =
        archive.file_names().filter_map(Result::ok).map(|name| name.into_owned()).collect();
    let mut templates = Vec::new();
    for name in names.iter().filter(|name| name.ends_with(".template.config/template.json")) {
        let base = &name[..name.len() - "template.json".len()];
        let mut file = |relative: &str| read_entry(&mut archive, &format!("{base}{relative}"));
        let Some(template) = file("template.json") else { continue };
        let ide_host = file("ide.host.json");
        let cli_host = file("dotnetcli.host.json");
        let localized = file("localize/templatestrings.pt-BR.json");
        let ide_strings = file("pt-BR/strings.json");
        let files = ManifestFiles {
            template: &template,
            ide_host: ide_host.as_deref(),
            cli_host: cli_host.as_deref(),
            localized: localized.as_deref(),
            ide_strings: ide_strings.as_deref(),
        };
        if let Ok(template) = manifest::parse(&files, package.source.clone()) {
            templates.push(template);
        }
    }
    Ok(templates)
}

fn read_entry(archive: &mut zip::ZipArchive<fs::File>, name: &str) -> Option<String> {
    let entry = archive.by_name(name).ok()?;
    if entry.size() > MAX_MANIFEST {
        return None;
    }
    let mut bytes = Vec::new();
    entry.take(MAX_MANIFEST).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads all the packages. Packages that cannot be opened are skipped.
pub fn read_all(packages: &[Package]) -> Vec<Template> {
    packages.iter().filter_map(|package| read_package(package).ok()).flatten().collect()
}

/// The project templates of the SDK that applies in `cwd` and of the user packages.
pub fn load(dotnet: &Dotnet, home: &Path, cwd: &Path) -> Result<Catalog, DotnetError> {
    refresh(dotnet, home, cwd, None)
}

/// Like [`load`], but gives back `cached` when the SDK and the package folders did not change.
pub fn refresh(
    dotnet: &Dotnet,
    home: &Path,
    cwd: &Path,
    cached: Option<&Catalog>,
) -> Result<Catalog, DotnetError> {
    let sdk = dotnet.sdk_version(cwd)?;
    let sdk_dir = dotnet_root(dotnet.program()).and_then(|root| sdk_templates_dir(&root, &sdk));
    let installed = installed_dir(home);
    let mut dirs: Vec<&Path> = vec![&installed];
    dirs.extend(sdk_dir.as_deref());
    let stamp = stamp(&dirs);
    if let Some(cached) = cached.filter(|cached| cached.sdk == sdk && cached.stamp == stamp) {
        return Ok(cached.clone());
    }
    let found = packages(sdk_dir.as_deref(), &installed);
    Ok(Catalog { stamp, templates: catalog::projects(read_all(&found)), sdk })
}

/// The catalog read once, with what is needed to know when it is out of date.
#[derive(Debug, Clone)]
pub struct Catalog {
    pub templates: Vec<Template>,
    pub sdk: SdkVersion,
    pub stamp: Vec<Option<SystemTime>>,
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    use super::*;

    /// Builds a `.nupkg` with the given files. Only tests write ZIPs.
    pub(crate) fn write_package(path: &Path, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, text) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    const CONSOLE: &str = r#"{
        // comentário como nos modelos reais
        "identity": "Teste.Console", "shortName": "console", "name": "Console App",
        "author": "Microsoft", "classifications": ["Common", "Console"],
        "tags": { "language": "C#", "type": "project" },
    }"#;

    #[test]
    fn reads_every_template_folder_of_a_package() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("a.nupkg");
        let pt = r#"{ "name": "Aplicativo de Console" }"#;
        write_package(
            &package,
            &[
                ("content/Console/.template.config/template.json", CONSOLE),
                ("content/Console/.template.config/localize/templatestrings.pt-BR.json", pt),
                (
                    "content/Item/.template.config/template.json",
                    r#"{"identity": "Item",
                "tags": {"type": "item"}}"#,
                ),
                ("content/Broken/.template.config/template.json", "{"),
                ("readme.txt", "x"),
            ],
        );
        let package = Package { path: package, source: TemplateSource::Sdk("10.0.16".into()) };
        let mut templates = read_package(&package).unwrap();
        templates.sort_by(|a, b| a.identity.cmp(&b.identity));
        assert_eq!(templates.len(), 2);
        assert_eq!(templates[1].name, "Aplicativo de Console");
        assert_eq!(templates[1].source, TemplateSource::Sdk("10.0.16".into()));
    }

    #[test]
    fn finds_sdk_and_installed_packages() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("dotnet");
        for version in ["9.0.4", "10.0.2", "10.0.16", "10.0.9-preview"] {
            fs::create_dir_all(root.join("templates").join(version)).unwrap();
        }
        write_package(&root.join("templates/10.0.16/sdk.nupkg"), &[]);
        fs::write(root.join("templates/10.0.16/notes.txt"), "x").unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(installed_dir(&home)).unwrap();
        write_package(&installed_dir(&home).join("extra.nupkg"), &[]);

        let sdk = SdkVersion { full: "10.0.116".into(), major: 10 };
        let sdk_dir = sdk_templates_dir(&root, &sdk).unwrap();
        assert_eq!(sdk_dir, root.join("templates/10.0.16"));
        let found = packages(Some(&sdk_dir), &installed_dir(&home));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].source, TemplateSource::Sdk("10.0.16".into()));
        assert!(matches!(found[1].source, TemplateSource::Installed(_)));
        assert!(sdk_templates_dir(&root, &SdkVersion { full: "8.0.1".into(), major: 8 }).is_none());
    }

    #[test]
    fn a_file_that_is_not_a_zip_is_an_error_and_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.nupkg");
        fs::write(&path, "not a zip").unwrap();
        let package = Package { path, source: TemplateSource::Sdk("x".into()) };
        assert!(read_package(&package).is_err());
        assert!(read_all(&[package]).is_empty());
    }
}

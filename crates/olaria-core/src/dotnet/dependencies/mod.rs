//! The "Dependências" node of a project: what the project file asks for, what the restore resolved
//! (`obj/project.assets.json`) and the warnings of the package audit.

pub mod assets;
pub mod audit;
pub mod from_csproj;
pub mod references;

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Low,
    Moderate,
    High,
    Critical,
}

impl Severity {
    pub fn parse(text: &str) -> Self {
        match text.to_ascii_lowercase().as_str() {
            "critical" => Self::Critical,
            "high" => Self::High,
            "moderate" | "medium" => Self::Moderate,
            _ => Self::Low,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "baixa",
            Self::Moderate => "moderada",
            Self::High => "alta",
            Self::Critical => "crítica",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageFlag {
    Vulnerable {
        severity: Severity,
        url: String,
    },
    Deprecated {
        reasons: Vec<String>,
        alternative: Option<String>,
    },
    Outdated {
        latest: String,
    },
    /// The restore did not find the package or the version.
    NotFound,
}

/// How serious the warnings of a node are, to choose its icon. Goes up the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Warning {
    /// Outdated: only a hint, no icon on the parents.
    Info,
    /// Amber: moderate or low vulnerability, deprecated, not restored.
    Caution,
    /// Red: high or critical vulnerability, package not found.
    Severe,
}

impl PackageFlag {
    pub fn warning(&self) -> Warning {
        match self {
            Self::Vulnerable { severity, .. } if *severity >= Severity::High => Warning::Severe,
            Self::NotFound => Warning::Severe,
            Self::Vulnerable { .. } | Self::Deprecated { .. } => Warning::Caution,
            Self::Outdated { .. } => Warning::Info,
        }
    }

    /// Text of the hint, in Portuguese.
    pub fn describe(&self) -> String {
        match self {
            Self::Vulnerable { severity, url } => {
                format!("Vulnerabilidade de severidade {}: {url}", severity.label())
            }
            Self::Deprecated { reasons, alternative } => {
                let why = match reasons.is_empty() {
                    true => String::new(),
                    false => format!(" ({})", reasons.join(", ")),
                };
                match alternative {
                    Some(other) => format!("Pacote obsoleto{why}. Use {other}."),
                    None => format!("Pacote obsoleto{why}."),
                }
            }
            Self::Outdated { latest } => format!("Há uma versão mais nova: {latest}."),
            Self::NotFound => "Pacote não encontrado na restauração.".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDep {
    pub id: String,
    /// As written in the project, such as `4.*` or `[1.0,2.0)`. Empty for transitive packages.
    pub requested: String,
    /// `None` while not restored.
    pub resolved: Option<String>,
    pub transitive: Vec<PackageDep>,
    pub flags: Vec<PackageFlag>,
    pub private_assets: Option<String>,
}

impl PackageDep {
    /// Version shown next to the name: the resolved one, else the requested one.
    pub fn version(&self) -> &str {
        self.resolved.as_deref().unwrap_or(&self.requested)
    }

    pub fn warning(&self) -> Option<Warning> {
        self.flags.iter().map(PackageFlag::warning).max()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDep {
    /// As written in `Include`, with `\` turned into `/`.
    pub include: String,
    pub path: PathBuf,
    pub name: String,
    pub exists: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzerDep {
    pub name: String,
    /// Package that brings it.
    pub package: String,
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssemblyDep {
    pub include: String,
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrameworkDeps {
    /// `net10.0`.
    pub moniker: String,
    /// `Microsoft.NETCore.App`, `Microsoft.AspNetCore.App`.
    pub frameworks: Vec<String>,
    pub packages: Vec<PackageDep>,
    pub projects: Vec<ProjectDep>,
    pub analyzers: Vec<AnalyzerDep>,
    pub assemblies: Vec<AssemblyDep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// `NU1101`.
    pub code: String,
    pub error: bool,
    pub message: String,
    pub package: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dependencies {
    pub frameworks: Vec<FrameworkDeps>,
    pub problems: Vec<Problem>,
    /// `obj/project.assets.json` exists and was read.
    pub restored: bool,
}

impl Dependencies {
    /// From the project file, then completed with the restore result if there is one.
    pub fn load(project_file: &Path) -> Self {
        let mut found = from_csproj::read(project_file).unwrap_or_default();
        if let Some(assets) = assets::read(&assets::file_of(project_file)) {
            assets.complete(&mut found);
        }
        found
    }

    /// Worst warning of the whole project, for the icon of "Dependências" and of the project.
    pub fn warning(&self) -> Option<Warning> {
        let packages = self.frameworks.iter().flat_map(|framework| &framework.packages);
        let restore = (!self.restored && self.has_packages()).then_some(Warning::Caution);
        let broken = self.problems.iter().any(|problem| problem.error).then_some(Warning::Severe);
        packages
            .filter_map(PackageDep::warning)
            .filter(|warning| *warning > Warning::Info)
            .chain(restore)
            .chain(broken)
            .max()
    }

    pub fn has_packages(&self) -> bool {
        self.frameworks.iter().any(|framework| !framework.packages.is_empty())
    }

    /// Adds the audit flags to the direct packages of every framework.
    pub fn apply_audit(&mut self, flags: &[(String, PackageFlag)]) {
        for package in self.frameworks.iter_mut().flat_map(|framework| &mut framework.packages) {
            for (id, flag) in flags.iter().filter(|(id, _)| id.eq_ignore_ascii_case(&package.id)) {
                debug_assert!(!id.is_empty());
                if !package.flags.contains(flag) {
                    package.flags.push(flag.clone());
                }
            }
        }
    }
}

//! Errors, warnings and messages shown in the error list.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// Who found the problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Build,
    /// The C# server, about the code as it is now.
    Live,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub path: PathBuf,
    /// Line and column starting at 0.
    pub position: (u32, u32),
    /// The same as `position` when only the start is known.
    pub end: (u32, u32),
    pub source: Source,
    /// Name of the project the file belongs to.
    pub project: Option<String>,
    /// The page about the code, when whoever found the problem tells it.
    pub help: Option<String>,
}

impl Problem {
    /// The page about the code.
    pub fn help_url(&self) -> Option<String> {
        self.help.clone().or_else(|| help_url(&self.code))
    }

    /// The columns separated by tabs, as Visual Studio copies a row.
    pub fn copied(&self) -> String {
        let severity = match self.severity {
            Severity::Error => "Erro",
            Severity::Warning => "Aviso",
            Severity::Info => "Mensagem",
        };
        [
            severity,
            &self.code,
            // One row stays one line when pasted in a spreadsheet.
            &self.message.lines().collect::<Vec<_>>().join(" "),
            self.project.as_deref().unwrap_or_default(),
            &self.path.display().to_string(),
            &(self.position.0 + 1).to_string(),
        ]
        .join("\t")
    }
}

/// Where Microsoft documents a code. `None` for those of other tools.
pub fn help_url(code: &str) -> Option<String> {
    let start = code.find(|c: char| c.is_ascii_digit())?;
    let (tool, number) = code.split_at(start);
    if !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let folder = match tool {
        "CS" => "dotnet/csharp/misc",
        "IDE" => "dotnet/fundamentals/code-analysis/style-rules",
        "CA" => "dotnet/fundamentals/code-analysis/quality-rules",
        "SYSLIB" => "dotnet/fundamentals/syslib-diagnostics",
        "NU" => "nuget/reference/errors-and-warnings",
        "MSB" => "visualstudio/msbuild/errors",
        "NETSDK" => {
            return Some("https://learn.microsoft.com/dotnet/core/tools/sdk-errors/".into());
        }
        _ => return None,
    };
    Some(format!("https://learn.microsoft.com/{folder}/{}", code.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_has_its_pages() {
        let page = |code| help_url(code).unwrap_or_default();
        assert_eq!(page("CS0103"), "https://learn.microsoft.com/dotnet/csharp/misc/cs0103");
        assert!(page("IDE0044").ends_with("/style-rules/ide0044"));
        assert!(page("CA1822").ends_with("/quality-rules/ca1822"));
        assert!(page("NU1101").ends_with("/errors-and-warnings/nu1101"));
        assert_eq!(help_url("SA1200"), None);
        assert_eq!(help_url("CSharp"), None);
        assert_eq!(help_url("CS01x3"), None);
        assert_eq!(help_url(""), None);
    }
}

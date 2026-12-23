//! The files the C# server writes to show code that is not in the solution: the source of a
//! package, a decompiled type or only its signatures (OLARIA-048).

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The original source, embedded in the package or downloaded from where it says.
    Source,
    Decompiled,
    /// Without decompiling, only what the library declares.
    Signatures,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataSource {
    pub origin: Origin,
    /// Name and version: `System.Text.Json 10.0.0.0`.
    pub library: Option<String>,
}

/// Whether the server wrote this file; such a file is not kept in the session nor in the recents.
pub fn is_generated(path: &Path) -> bool {
    path.starts_with(std::env::temp_dir().join("MetadataAsSource"))
}

/// What the file is, or `None` for a file of the user's.
pub fn describe(path: &Path, text: &str) -> Option<MetadataSource> {
    if !is_generated(path) {
        return None;
    }
    // The folder has the name of what found the code: `PdbSourceDocumentMetadataAsSource…`.
    let is_source =
        path.components().any(|part| part.as_os_str().to_string_lossy().starts_with("Pdb"));
    let origin = match text.contains("// Decompiled with ICSharpCode.Decompiler") {
        _ if is_source => Origin::Source,
        true => Origin::Decompiled,
        false => Origin::Signatures,
    };
    Some(MetadataSource { origin, library: library(text) })
}

/// From `#region Assembly System.Text.Json, Version=10.0.0.0, Culture=neutral, …`.
fn library(text: &str) -> Option<String> {
    let first = text.trim_start_matches('\u{feff}').lines().next()?;
    let mut parts = first.strip_prefix("#region Assembly ")?.split(", ");
    let name = parts.next()?;
    let version = parts.find_map(|part| part.strip_prefix("Version="))?;
    Some(format!("{name} {version}"))
}

impl MetadataSource {
    /// What the tab's title says after the type.
    pub fn tag(&self) -> &'static str {
        match self.origin {
            Origin::Source => "[da fonte]",
            Origin::Decompiled => "[descompilado]",
            Origin::Signatures => "[metadados]",
        }
    }

    /// The strip above the code.
    pub fn warning(&self) -> String {
        let of = self.library.as_ref().map(|name| format!(" de {name}")).unwrap_or_default();
        match self.origin {
            Origin::Source => "Fonte original do pacote, somente leitura.".into(),
            Origin::Decompiled => {
                format!("Este código foi descompilado{of}. Não é a fonte original.")
            }
            Origin::Signatures => {
                format!("Só as assinaturas{of}. A fonte não está disponível.")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "\u{feff}#region Assembly System.Text.Json, Version=10.0.0.0, \
                          Culture=neutral, PublicKeyToken=cc7b13ffcd2ddd51\r\n// /x.dll\r\n";

    #[test]
    fn tells_where_the_code_came_from() {
        let folder = std::env::temp_dir().join("MetadataAsSource/9cf8");
        let of = |path: &str, text: &str| describe(&folder.join(path), text).unwrap();

        let file = "DecompilationMetadataAsSourceFileProvider/70bb/JsonSerializer.cs";
        let decompiled =
            of(file, &format!("{HEADER}// Decompiled with ICSharpCode.Decompiler 9\n"));
        assert_eq!(decompiled.tag(), "[descompilado]");
        assert_eq!(
            decompiled.warning(),
            "Este código foi descompilado de System.Text.Json 10.0.0.0. Não é a fonte original."
        );
        assert_eq!(of(file, HEADER).origin, Origin::Signatures);

        let source = of("PdbSourceDocumentMetadataAsSourceFileProvider/a/X.cs", "class X { }");
        assert_eq!((source.tag(), source.library), ("[da fonte]", None));
        assert_eq!(describe(Path::new("/loja/X.cs"), HEADER), None);
    }
}

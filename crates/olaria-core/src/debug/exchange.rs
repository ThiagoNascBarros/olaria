//! "Exportar" and "Importar" of the breakpoints window: a JSON file, with paths from the folder of
//! the solution so it works on another machine.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::breakpoint::Breakpoint;

/// End of the name of the exported files.
pub const EXTENSION: &str = "olaria-breakpoints.json";

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    breakpoints: Vec<Breakpoint>,
}

pub fn export(points: &[Breakpoint], root: &Path) -> String {
    let relative = |point: &Breakpoint| {
        let path = point.path.strip_prefix(root).unwrap_or(&point.path).to_path_buf();
        Breakpoint { path, ..point.clone() }
    };
    let file = File { version: 1, breakpoints: points.iter().map(relative).collect() };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

pub fn import(text: &str, root: &Path) -> Result<Vec<Breakpoint>, String> {
    let file: File = serde_json::from_str(text)
        .map_err(|_| "O arquivo não tem pontos de interrupção da Olaria.".to_owned())?;
    let absolute = |point: Breakpoint| match point.function {
        Some(_) => point,
        None => Breakpoint { path: root.join(&point.path), ..point },
    };
    Ok(file.breakpoints.into_iter().map(absolute).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_in_another_folder() {
        let points = [
            Breakpoint {
                id: 1,
                condition: Some("a > 1".into()),
                message: Some("oi {a}".into()),
                labels: vec!["entrada".into()],
                ..Breakpoint::at("/casa/Loja/Api/Program.cs", 3)
            },
            Breakpoint { id: 2, after: Some(1), ..Breakpoint::of_function("Pedido.Calcular") },
        ];
        let text = export(&points, Path::new("/casa/Loja"));
        assert!(!text.contains("/casa"));
        let read = import(&text, Path::new("/outra")).unwrap();
        assert_eq!(read[0].path, Path::new("/outra/Api/Program.cs"));
        assert_eq!(Breakpoint { path: points[0].path.clone(), ..read[0].clone() }, points[0]);
        assert_eq!(read[1], points[1]);
        assert!(import("{}", Path::new("/")).is_err());
    }
}

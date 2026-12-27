//! Test playlists: the `.playlist` files of Visual Studio (version 1.0), a list of tests by full
//! name that the Test Explorer can show alone and run.

use std::path::{Path, PathBuf};

use crate::dotnet::testing::TestId;

/// Full name of a test, as the playlist writes it: `Namespace.Class.Method`.
pub fn test_name(id: &TestId) -> String {
    format!("{}.{}", id.class, id.method)
}

/// The names in a playlist, in order. Rules of version 2.0 are not supported and are left out.
pub fn read(text: &str) -> Result<Vec<String>, roxmltree::Error> {
    let document = roxmltree::Document::parse(text.trim_start_matches('\u{feff}'))?;
    Ok(document
        .descendants()
        .filter(|node| node.has_tag_name("Add"))
        .filter_map(|node| node.attribute("Test"))
        .map(str::to_owned)
        .collect())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A playlist with these tests, as Visual Studio writes it.
pub fn write(names: &[String]) -> String {
    let mut text = String::from("<Playlist Version=\"1.0\">");
    for name in names {
        text.push_str(&format!("<Add Test=\"{}\" />", escape(name)));
    }
    text.push_str("</Playlist>");
    text
}

/// A name for a new playlist in `folder`: `Playlist1.playlist`, `Playlist2.playlist`…
pub fn new_file(folder: &Path) -> PathBuf {
    (1..)
        .map(|number| folder.join(format!("Playlist{number}.playlist")))
        .find(|path| !path.exists())
        .unwrap_or_else(|| folder.join("Playlist.playlist"))
}

/// The playlists in the solution folder, without going into `bin` and `obj`.
pub fn find(folder: &Path) -> Vec<PathBuf> {
    find_with_extension(folder, "playlist")
}

/// The `.runsettings` files of the solution, which "Configurar Configurações de Execução" lists.
pub fn find_run_settings(folder: &Path) -> Vec<PathBuf> {
    find_with_extension(folder, "runsettings")
}

fn find_with_extension(folder: &Path, extension: &str) -> Vec<PathBuf> {
    let skip = |name: &std::ffi::OsStr| name == "bin" || name == "obj" || name == ".git";
    let mut found: Vec<PathBuf> = ignore::WalkBuilder::new(folder)
        .max_depth(Some(3))
        .filter_entry(move |entry| !skip(entry.file_name()))
        .build()
        .flatten()
        .map(ignore::DirEntry::into_path)
        .filter(|path| path.extension().is_some_and(|it| it == extension))
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_like_visual_studio() {
        let names = vec!["Loja.Testes.PedidoTestes.Soma".to_owned(), "A.B<int>.C".to_owned()];
        let text = write(&names);
        assert_eq!(
            text,
            "<Playlist Version=\"1.0\"><Add Test=\"Loja.Testes.PedidoTestes.Soma\" /><Add Test=\"A.B&lt;int&gt;.C\" /></Playlist>"
        );
        assert_eq!(read(&text).unwrap(), names);
        assert!(read("<x").is_err());
    }

    #[test]
    fn new_files_and_files_found() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(new_file(dir.path()), dir.path().join("Playlist1.playlist"));
        std::fs::write(dir.path().join("Playlist1.playlist"), write(&[])).unwrap();
        assert_eq!(new_file(dir.path()), dir.path().join("Playlist2.playlist"));
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        std::fs::write(dir.path().join("bin/x.playlist"), "").unwrap();
        std::fs::write(dir.path().join("teste.runsettings"), "").unwrap();
        assert_eq!(find(dir.path()), [dir.path().join("Playlist1.playlist")]);
        assert_eq!(find_run_settings(dir.path()), [dir.path().join("teste.runsettings")]);
    }
}

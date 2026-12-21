//! Handing a folder to the desktop: the file manager.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// A program to start, with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
}

/// How to show `path` in the file manager: `gio open`, or else `xdg-open`, on the folder (for a
/// file, the folder it is in). `None` if neither is in `search_path` (the `PATH` variable).
pub fn file_manager_command(path: &Path, search_path: Option<&OsStr>) -> Option<Launch> {
    let folder = match path.is_dir() {
        true => path,
        false => path.parent()?,
    };
    let find = |name: &str| {
        std::env::split_paths(search_path?)
            .map(|dir| dir.join(name))
            .find(|program| program.is_file())
    };
    if let Some(program) = find("gio") {
        let arguments = vec!["open".into(), folder.as_os_str().to_owned()];
        return Some(Launch { program, arguments });
    }
    let program = find("xdg-open")?;
    Some(Launch { program, arguments: vec![folder.as_os_str().to_owned()] })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn prefers_gio_then_xdg_open_and_opens_the_folder_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("a"), dir.path().join("b"));
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let project = dir.path().join("Loja");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("Program.cs"), "").unwrap();
        let search = std::env::join_paths([&first, &second]).unwrap();

        assert_eq!(file_manager_command(&project, Some(&search)), None);
        assert_eq!(file_manager_command(&project, None), None);

        fs::write(second.join("xdg-open"), "").unwrap();
        let launch = file_manager_command(&project.join("Program.cs"), Some(&search)).unwrap();
        assert_eq!(launch.program, second.join("xdg-open"));
        assert_eq!(launch.arguments, vec![project.clone().into_os_string()]);

        fs::write(first.join("gio"), "").unwrap();
        let launch = file_manager_command(&project, Some(&search)).unwrap();
        assert_eq!(launch.program, first.join("gio"));
        assert_eq!(launch.arguments, vec![OsString::from("open"), project.into_os_string()]);
    }
}

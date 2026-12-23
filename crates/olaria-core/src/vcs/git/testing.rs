//! A repository in a temporary folder, for the tests.

use std::{fs, path::Path};

use super::Repository;

pub(super) struct Sandbox {
    pub repository: Repository,
    dir: tempfile::TempDir,
}

impl Sandbox {
    /// Empty, on `main`, with Ana as the author.
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repository = Repository::create(dir.path()).unwrap();
        let sandbox = Self { repository, dir };
        for (name, value) in [
            ("user.name", "Ana"),
            ("user.email", "ana@example.com"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            sandbox.git(&["config", name, value]);
        }
        sandbox.git(&["symbolic-ref", "HEAD", "refs/heads/main"]);
        sandbox
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Runs Git and returns what it wrote.
    pub fn git(&self, arguments: &[&str]) -> String {
        String::from_utf8(self.repository.run(arguments).unwrap()).unwrap()
    }

    pub fn write(&self, name: &str, text: &str) {
        let path = self.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Writes a file and commits it.
    pub fn commit(&self, name: &str, text: &str, message: &str) {
        self.write(name, text);
        self.git(&["add", "--", name]);
        self.git(&["commit", "-q", "-m", message]);
    }

    /// A bare repository as `origin`, with `main` pushed.
    pub fn with_server(&self) -> tempfile::TempDir {
        let server = tempfile::tempdir().unwrap();
        self.git(&[
            "init",
            "-q",
            "--bare",
            "--initial-branch=main",
            server.path().to_str().unwrap(),
        ]);
        self.git(&["remote", "add", "origin", server.path().to_str().unwrap()]);
        self.git(&["push", "-q", "--set-upstream", "origin", "main"]);
        server
    }
}

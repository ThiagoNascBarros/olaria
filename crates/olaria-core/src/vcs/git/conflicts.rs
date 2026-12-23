//! The files of a merge that Git could not join (OLARIA-060).

use std::path::Path;

use super::{GitError, MergeSide, Repository};
use crate::editing::document::{Document, IfChanged, decode_text};

/// Where each side comes from: `feature/x a1b2c3d`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideNames {
    pub incoming: String,
    pub current: String,
}

/// The versions of a file, with `\n` as the line ending.
#[derive(Debug, Clone)]
pub struct Versions {
    pub base: String,
    pub current: String,
    pub incoming: String,
    /// The file as it is now, with Git's markers or already solved in part.
    pub text: String,
    pub document: Document,
}

#[derive(Debug, Clone)]
pub enum ConflictKind {
    Text(Box<Versions>),
    /// One side does not have the file.
    Missing(MergeSide),
    /// An image, a link and the like: only one of the sides can be taken whole.
    NotText,
}

#[derive(Debug, Clone)]
pub struct ConflictFile {
    pub names: SideNames,
    pub kind: ConflictKind,
}

/// A version in the index.
struct Stage {
    is_file: bool,
    hash: String,
}

impl Repository {
    /// The base, the current and the incoming versions of a file, for those there are.
    fn stages(&self, path: &Path) -> Result<[Option<Stage>; 3], GitError> {
        let mut found = [None, None, None];
        let arguments = ["ls-files", "--unmerged", "-z", "--"].map(std::ffi::OsStr::new);
        let output = self.run(arguments.into_iter().chain([path.as_os_str()]))?;
        for entry in String::from_utf8_lossy(&output).split('\0') {
            // `100644 <hash> 2<tab>path`
            let mut parts = entry.split_whitespace();
            let (Some(mode), Some(hash), Some(stage)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let slot = stage.parse::<usize>().ok().and_then(|stage| stage.checked_sub(1));
            if let Some(slot) = slot.and_then(|slot| found.get_mut(slot)) {
                *slot = Some(Stage { is_file: mode.starts_with("100"), hash: hash.to_owned() });
            }
        }
        Ok(found)
    }

    fn stage_text(&self, stage: &Stage) -> Result<Option<String>, GitError> {
        if !stage.is_file {
            return Ok(None);
        }
        let bytes = self.run(["cat-file", "blob", &stage.hash])?;
        Ok(decode_text(&bytes).map(|text| text.replace("\r\n", "\n")))
    }

    fn side_names(&self) -> Result<SideNames, GitError> {
        let heads = ["REBASE_HEAD", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"];
        let name = |head: &str| -> Option<String> {
            let format = ["log", "--max-count=1", "--format=%h%x1f%s", head, "--"];
            let commit = String::from_utf8_lossy(&self.run(format).ok()?).trim().to_owned();
            let (hash, subject) = commit.split_once('\u{1f}')?;
            let points = format!("--points-at={head}");
            let branches = ["for-each-ref", "--format=%(refname:short)", &points];
            let folders = ["refs/heads", "refs/remotes"];
            let branches = self.run(branches.into_iter().chain(folders)).ok()?;
            let branches = String::from_utf8_lossy(&branches);
            Some(format!("{} {hash}", branches.lines().next().unwrap_or(subject)))
        };
        let status = self.status()?;
        let current = match (status.branch, name("HEAD")) {
            (Some(branch), Some(name)) => {
                format!("{branch} {}", name.rsplit(' ').next().unwrap_or_default())
            }
            (branch, name) => name.or(branch).unwrap_or_default(),
        };
        let incoming = heads.into_iter().find_map(name);
        // Without a commit coming in, it is a stash being applied.
        let incoming = incoming.unwrap_or_else(|| "alterações guardadas".to_owned());
        Ok(SideNames { incoming, current })
    }

    pub fn conflict(&self, path: &Path) -> Result<ConflictFile, GitError> {
        let names = self.side_names()?;
        let [base, current, incoming] = self.stages(path)?;
        let (current, incoming) = match (current, incoming) {
            (Some(current), Some(incoming)) => (current, incoming),
            (None, None) if base.is_none() => {
                let name = path.display();
                return Err(GitError::Failed(format!("{name} não tem mais conflitos.")));
            }
            (None, _) => {
                return Ok(ConflictFile { names, kind: ConflictKind::Missing(MergeSide::Current) });
            }
            (_, None) => {
                return Ok(ConflictFile {
                    names,
                    kind: ConflictKind::Missing(MergeSide::Incoming),
                });
            }
        };
        let base = base.map_or(Ok(Some(String::new())), |base| self.stage_text(&base))?;
        let (current, incoming) = (self.stage_text(&current)?, self.stage_text(&incoming)?);
        let file = self.root().join(path);
        // Following a link could lead to writing outside the repository.
        let is_file = file.symlink_metadata()?.is_file();
        let kind = match (base, current, incoming) {
            (Some(base), Some(current), Some(incoming)) if is_file => {
                let (document, text) = Document::open(&file).map_err(failed)?;
                let versions = Versions { base, current, incoming, text, document };
                ConflictKind::Text(Box::new(versions))
            }
            _ => ConflictKind::NotText,
        };
        Ok(ConflictFile { names, kind })
    }

    /// Writes the result, if the file did not change since it was read. When everything is solved
    /// it is staged, which is how Git knows.
    pub fn save_merge(
        &self,
        path: &Path,
        mut document: Document,
        text: &str,
        solved: bool,
    ) -> Result<(), GitError> {
        document.save(text, IfChanged::Fail).map_err(failed)?;
        match solved {
            true => self.stage(&[path.to_path_buf()]),
            false => Ok(()),
        }
    }

    /// Solves a conflict by taking the whole file from one side.
    pub fn take_side(&self, path: &Path, side: MergeSide) -> Result<(), GitError> {
        let side = match side {
            MergeSide::Incoming => "--theirs",
            MergeSide::Current => "--ours",
        };
        self.run_on(&["checkout", side], &[path.to_path_buf()])?;
        self.stage(&[path.to_path_buf()])
    }

    /// Solves a conflict by deleting the file.
    pub fn delete_conflicted(&self, path: &Path) -> Result<(), GitError> {
        self.run_on(&["rm", "--quiet", "--force"], &[path.to_path_buf()])
    }
}

fn failed(error: impl std::fmt::Display) -> GitError {
    GitError::Failed(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{super::testing::Sandbox, *};
    use crate::vcs::git::Merge;

    fn stop(sandbox: &Sandbox, branch: &str) {
        assert!(sandbox.repository.run(["merge", "-q", branch]).is_err());
    }

    #[test]
    fn reads_and_writes_the_three_versions() {
        let sandbox = Sandbox::new();
        let (git, path) = (&sandbox.repository, Path::new("a.cs"));
        sandbox.commit("a.cs", "um\r\ndois\r\ntrês\r\n", "Cria");
        sandbox.git(&["switch", "-q", "-c", "outra"]);
        sandbox.commit("a.cs", "um\r\nDOIS\r\ntrês\r\n", "Deles");
        sandbox.git(&["switch", "-q", "main"]);
        sandbox.commit("a.cs", "um\r\n2\r\ntrês\r\n", "Meu");
        assert!(git.conflict(path).is_err());
        stop(&sandbox, "outra");
        let conflict = git.conflict(path).unwrap();
        assert!(conflict.names.incoming.starts_with("outra "));
        assert!(conflict.names.current.starts_with("main "));
        let ConflictKind::Text(versions) = conflict.kind else { panic!() };
        let Versions { base, current, incoming, text, document } = *versions;
        assert_eq!((base.as_str(), current.as_str()), ("um\ndois\ntrês\n", "um\n2\ntrês\n"));
        let mut merge = Merge::new(&base, &current, &incoming, false);
        merge.resume(&text);
        assert_eq!(merge.pending(), 1);

        // Saved with a conflict still marked: Git goes on waiting.
        let marked = merge.marked_text("main", "base", "outra");
        git.save_merge(path, document.clone(), &marked, false).unwrap();
        assert_eq!(git.status().unwrap().conflicts.len(), 1);
        assert!(git.save_merge(path, document, "x", true).is_err());

        let ConflictKind::Text(versions) = git.conflict(path).unwrap().kind else { panic!() };
        merge.pick_all(MergeSide::Incoming);
        git.save_merge(path, versions.document, &merge.text(), true).unwrap();
        assert!(git.status().unwrap().conflicts.is_empty());
        let file = fs::read_to_string(sandbox.path().join(path)).unwrap();
        assert_eq!(file, "um\r\nDOIS\r\ntrês\r\n");
    }

    #[test]
    fn a_deleted_file_is_kept_or_goes_away() {
        for keep in [true, false] {
            let sandbox = Sandbox::new();
            let (git, path) = (&sandbox.repository, Path::new("a.cs"));
            sandbox.commit("a.cs", "um\n", "Cria");
            sandbox.git(&["switch", "-q", "-c", "outra"]);
            sandbox.git(&["rm", "-q", "a.cs"]);
            sandbox.git(&["commit", "-q", "-m", "Exclui"]);
            sandbox.git(&["switch", "-q", "main"]);
            sandbox.commit("a.cs", "dois\n", "Muda");
            stop(&sandbox, "outra");
            let kind = git.conflict(path).unwrap().kind;
            assert!(matches!(kind, ConflictKind::Missing(MergeSide::Incoming)));
            match keep {
                true => git.stage(&[path.to_path_buf()]).unwrap(),
                false => git.delete_conflicted(path).unwrap(),
            }
            assert!(git.status().unwrap().conflicts.is_empty());
            assert_eq!(sandbox.path().join(path).exists(), keep);
        }
    }

    #[test]
    fn a_binary_file_is_taken_whole() {
        let sandbox = Sandbox::new();
        let (git, path) = (&sandbox.repository, Path::new("a.bin"));
        sandbox.commit("a.bin", "\0um", "Cria");
        sandbox.git(&["switch", "-q", "-c", "outra"]);
        sandbox.commit("a.bin", "\0deles", "Deles");
        sandbox.git(&["switch", "-q", "main"]);
        sandbox.commit("a.bin", "\0meu", "Meu");
        stop(&sandbox, "outra");
        assert!(matches!(git.conflict(path).unwrap().kind, ConflictKind::NotText));
        git.take_side(path, MergeSide::Incoming).unwrap();
        assert!(git.status().unwrap().conflicts.is_empty());
        assert_eq!(fs::read(sandbox.path().join(path)).unwrap(), b"\0deles");
    }
}

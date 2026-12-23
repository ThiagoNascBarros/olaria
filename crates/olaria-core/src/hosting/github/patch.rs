//! GitHub gives only the hunks of each file; a patch also says which file they are of.

use crate::vcs::git::ChangeKind;

/// A path as Git writes it when it has something that would end the line.
fn quoted(prefix: &str, path: &str) -> String {
    let path = format!("{prefix}{path}");
    if !path.contains(['"', '\\', '\n', '\t', '\r']) {
        return path;
    }
    let mut text = String::from("\"");
    for letter in path.chars() {
        match letter {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            '\n' => text.push_str("\\n"),
            '\t' => text.push_str("\\t"),
            '\r' => text.push_str("\\r"),
            letter => text.push(letter),
        }
    }
    text.push('"');
    text
}

pub(super) fn whole(kind: ChangeKind, path: &str, original: Option<&str>, hunks: &str) -> String {
    let (old, new) = (quoted("a/", original.unwrap_or(path)), quoted("b/", path));
    let mut text = format!("diff --git {old} {new}\n");
    match kind {
        ChangeKind::Added => text.push_str("new file mode 100644\n"),
        ChangeKind::Deleted => text.push_str("deleted file mode 100644\n"),
        ChangeKind::Renamed => {
            let from = quoted("", original.unwrap_or(path));
            text.push_str(&format!("rename from {from}\nrename to {}\n", quoted("", path)));
        }
        _ => {}
    }
    if !hunks.is_empty() {
        let old = if kind == ChangeKind::Added { "/dev/null" } else { &old };
        let new = if kind == ChangeKind::Deleted { "/dev/null" } else { &new };
        text.push_str(&format!("--- {old}\n+++ {new}\n{hunks}\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_which_file_it_is_of() {
        let hunk = "@@ -1 +1 @@\n-a\n+b";
        assert_eq!(
            whole(ChangeKind::Modified, "a b.cs", None, hunk),
            "diff --git a/a b.cs b/a b.cs\n--- a/a b.cs\n+++ b/a b.cs\n@@ -1 +1 @@\n-a\n+b\n"
        );
        let renamed = whole(ChangeKind::Renamed, "novo.cs", Some("velho.cs"), "");
        assert_eq!(
            renamed,
            "diff --git a/velho.cs b/novo.cs\nrename from velho.cs\nrename to novo.cs\n"
        );
        assert!(whole(ChangeKind::Added, "x", None, hunk).contains("--- /dev/null\n+++ b/x\n"));
        assert!(whole(ChangeKind::Added, "a\"b", None, hunk).contains(r#"+++ "b/a\"b""#));
    }
}

//! Leitura da saída do `git` (texto → tipos). Sem IO.

use std::{ffi::OsString, os::unix::ffi::OsStringExt as _, path::PathBuf};

use jiff::Timestamp;

use super::model::{Branch, Change, ChangeKind, Commit, Status};

pub(super) fn parse_status(output: &[u8]) -> Status {
    let mut status = Status { has_commits: true, ..Status::default() };
    let mut records = output.split(|byte| *byte == 0);
    let path = |bytes: &[u8]| PathBuf::from(OsString::from_vec(bytes.to_vec()));
    while let Some(record) = records.next() {
        let states = record.split(|byte| *byte == b' ').nth(1);
        // O caminho vem depois de uma quantidade fixa de campos e pode ter espaços.
        let after = |fields: usize| record.splitn(fields + 1, |byte| *byte == b' ').nth(fields);
        match record.first() {
            Some(b'#') => parse_header(&String::from_utf8_lossy(record), &mut status),
            Some(b'1') => {
                if let (Some(states), Some(name)) = (states, after(8)) {
                    add_change(&mut status, states, path(name), None);
                }
            }
            Some(b'2') => {
                let original = records.next().map(path);
                if let (Some(states), Some(name)) = (states, after(9)) {
                    add_change(&mut status, states, path(name), original);
                }
            }
            Some(b'u') => {
                if let Some(name) = after(10) {
                    let kind = ChangeKind::Conflicted;
                    status.conflicts.push(Change { path: path(name), original: None, kind });
                }
            }
            Some(b'?') => {
                let name = record.get(2..).unwrap_or_default();
                let kind = ChangeKind::Untracked;
                status.changes.push(Change { path: path(name), original: None, kind });
            }
            _ => {}
        }
    }
    status
}

fn parse_header(line: &str, status: &mut Status) {
    let mut parts = line.trim_start_matches("# ").splitn(2, ' ');
    let (Some(name), Some(value)) = (parts.next(), parts.next()) else { return };
    match name {
        "branch.oid" => status.has_commits = value != "(initial)",
        "branch.head" if value != "(detached)" => status.branch = Some(value.to_owned()),
        "branch.upstream" => status.upstream = Some(value.to_owned()),
        "branch.ab" => {
            let mut counts = value.split(' ').map(|count| count[1..].parse().unwrap_or(0));
            status.ahead = counts.next().unwrap_or(0);
            status.behind = counts.next().unwrap_or(0);
        }
        _ => {}
    }
}

/// `states` são duas letras: a situação do que está preparado e a do que não está.
fn add_change(status: &mut Status, states: &[u8], path: PathBuf, original: Option<PathBuf>) {
    let kind = |state: u8| match state {
        b'.' => None,
        b'A' => Some(ChangeKind::Added),
        b'D' => Some(ChangeKind::Deleted),
        b'R' | b'C' => Some(ChangeKind::Renamed),
        _ => Some(ChangeKind::Modified),
    };
    let [staged, unstaged] = states else { return };
    if let Some(kind) = kind(*staged) {
        let original = original.clone().filter(|_| kind == ChangeKind::Renamed);
        status.staged.push(Change { path: path.clone(), original, kind });
    }
    if let Some(kind) = kind(*unstaged) {
        let original = original.filter(|_| kind == ChangeKind::Renamed);
        status.changes.push(Change { path, original, kind });
    }
}

pub(super) fn parse_branches(text: &str) -> Vec<Branch> {
    let mut branches: Vec<Branch> = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\0');
        let (Some(head), Some(name), Some(symref)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if let Some(name) = name.strip_prefix("refs/heads/") {
            let is_current = head == "*";
            branches.push(Branch { name: name.to_owned(), is_current, is_remote: false });
        } else if let Some((_, name)) =
            name.strip_prefix("refs/remotes/").and_then(|name| name.split_once('/'))
            // `origin/HEAD` é só um apelido para outra.
            && symref.is_empty()
            && !branches.iter().any(|branch| branch.name == name)
        {
            branches.push(Branch { name: name.to_owned(), is_current: false, is_remote: true });
        }
    }
    branches
}

pub(super) fn parse_log(text: &str) -> Vec<Commit> {
    let commits = text.split('\0').filter_map(|record| {
        let mut fields = record.splitn(4, '\u{1f}');
        Some(Commit {
            hash: fields.next().filter(|hash| !hash.is_empty())?.to_owned(),
            author: fields.next()?.to_owned(),
            time: Timestamp::from_second(fields.next()?.parse().ok()?).ok()?,
            subject: fields.next()?.to_owned(),
        })
    });
    commits.collect()
}

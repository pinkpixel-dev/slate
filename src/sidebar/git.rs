use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GitMarker {
    Modified,
    Added,
    Untracked,
    Deleted,
    Conflict,
    Renamed,
    Ignored,
}

/// Lines added and removed by one file's changes, from `git diff --numstat`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffStat {
    pub added: u64,
    pub removed: u64,
}

/// What changed at one path. Files carry line counts when git can measure
/// them; folders only carry the highest-priority marker of what's beneath.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GitChange {
    pub marker: GitMarker,
    pub stat: Option<DiffStat>,
}

impl GitMarker {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Untracked => "U",
            Self::Deleted => "D",
            Self::Conflict => "C",
            Self::Renamed => "R",
            Self::Ignored => "I",
        }
    }

    fn priority(self) -> u8 {
        match self {
            Self::Conflict => 6,
            Self::Modified => 5,
            Self::Deleted => 4,
            Self::Renamed => 3,
            Self::Added => 2,
            Self::Untracked => 1,
            Self::Ignored => 0,
        }
    }

    fn merge(self, other: Self) -> Self {
        if self.priority() >= other.priority() { self } else { other }
    }
}

fn marker_for_xy(x: u8, y: u8) -> Option<GitMarker> {
    if x == b'?' && y == b'?' {
        return Some(GitMarker::Untracked);
    }
    if x == b'!' && y == b'!' {
        return Some(GitMarker::Ignored);
    }
    if x == b'U' || y == b'U' || (x == b'A' && y == b'A') || (x == b'D' && y == b'D') {
        return Some(GitMarker::Conflict);
    }
    if x == b'R' || y == b'R' {
        return Some(GitMarker::Renamed);
    }
    if x == b'A' || y == b'A' {
        return Some(GitMarker::Added);
    }
    if x == b'D' || y == b'D' {
        return Some(GitMarker::Deleted);
    }
    if x == b'M' || y == b'M' || x == b'T' || y == b'T' {
        return Some(GitMarker::Modified);
    }
    None
}

fn git_root(dir: &Path) -> Option<PathBuf> {
    let out = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(dir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let root = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if root.is_empty() { None } else { Some(PathBuf::from(root)) }
}

/// Returns git status keyed by absolute path, including propagated markers
/// for ancestor directories up to the git root.
pub(crate) fn status_map(dir: &Path) -> HashMap<PathBuf, GitChange> {
    let Some(root) = git_root(dir) else {
        return HashMap::new();
    };
    let out = Command::new("git")
        .args(["status", "--porcelain=v1", "-z", "--untracked-files=normal"])
        .current_dir(&root)
        .output();
    let Ok(out) = out else {
        return HashMap::new();
    };
    if !out.status.success() {
        return HashMap::new();
    }

    let stats = numstats(&root);
    let mut map: HashMap<PathBuf, GitChange> = HashMap::new();
    let mut parts = out.stdout.split(|b| *b == 0).filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let x = entry[0];
        let y = entry[1];
        let Some(marker) = marker_for_xy(x, y) else { continue };
        // entry is "XY path" (path starts at byte 3)
        let path_bytes = &entry[3..];
        let path = root.join(PathBuf::from(String::from_utf8_lossy(path_bytes).as_ref()));
        let stat = stats.get(&path).copied();
        insert_with_ancestors(&mut map, &root, path, GitChange { marker, stat });

        // Renames/copies: next entry is old path, we already marked new path.
        if x == b'R' || x == b'C' {
            let _ = parts.next();
        }
    }
    map
}

/// Measures each file against the last commit, so staged and unstaged edits
/// count once. A repository with no commits has no HEAD to compare with, so
/// fall back to its two halves.
fn numstats(root: &Path) -> HashMap<PathBuf, DiffStat> {
    let mut stats = HashMap::new();
    let head = Command::new("git")
        .args(["diff", "HEAD", "--numstat", "-z"])
        .current_dir(root)
        .output();
    if let Ok(out) = head {
        if out.status.success() {
            collect_numstat(&out.stdout, root, &mut stats);
            return stats;
        }
    }
    for args in [
        &["diff", "--numstat", "-z"][..],
        &["diff", "--cached", "--numstat", "-z"][..],
    ] {
        let Ok(out) = Command::new("git").args(args).current_dir(root).output() else {
            continue;
        };
        if out.status.success() {
            collect_numstat(&out.stdout, root, &mut stats);
        }
    }
    stats
}

/// Reads `git diff --numstat -z` output. Each entry is
/// `added\tremoved\tpath\0`; renames have an empty path followed by the old
/// and new ones. Binary files report `-` and are left out.
fn collect_numstat(bytes: &[u8], root: &Path, stats: &mut HashMap<PathBuf, DiffStat>) {
    let mut parts = bytes.split(|b| *b == 0);
    while let Some(entry) = parts.next() {
        if entry.is_empty() {
            continue;
        }
        let mut fields = entry.splitn(3, |b| *b == b'\t');
        let (Some(added), Some(removed), Some(path)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let path = if path.is_empty() {
            let _old = parts.next();
            let Some(new) = parts.next() else { break };
            new
        } else {
            path
        };
        let (Some(added), Some(removed)) = (parse_count(added), parse_count(removed)) else {
            continue;
        };
        let stat = stats
            .entry(root.join(PathBuf::from(String::from_utf8_lossy(path).as_ref())))
            .or_default();
        stat.added += added;
        stat.removed += removed;
    }
}

fn parse_count(bytes: &[u8]) -> Option<u64> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn insert_with_ancestors(map: &mut HashMap<PathBuf, GitChange>, root: &Path, path: PathBuf, change: GitChange) {
    map.entry(path.clone())
        .and_modify(|m| *m = merge_change(*m, change))
        .or_insert(change);
    let marker = GitChange { marker: change.marker, stat: None };
    let mut cur = path.parent();
    while let Some(dir) = cur {
        map.entry(dir.to_path_buf())
            .and_modify(|m| *m = merge_change(*m, marker))
            .or_insert(marker);
        if dir == root {
            break;
        }
        cur = dir.parent();
    }
}

fn merge_change(current: GitChange, change: GitChange) -> GitChange {
    let stat = match (current.stat, change.stat) {
        (Some(a), Some(b)) => Some(DiffStat {
            added: a.added + b.added,
            removed: a.removed + b.removed,
        }),
        (a, b) => a.or(b),
    };
    GitChange {
        marker: current.marker.merge(change.marker),
        stat,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_repo(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("slate-git-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn git(dir: &Path, args: &[&str]) -> bool {
        Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .is_ok_and(|out| out.status.success())
    }

    #[test]
    fn numstat_reads_files_renames_and_binaries() {
        let root = Path::new("repo");
        let mut stats = HashMap::new();
        collect_numstat(b"3\t1\tsrc/a.rs\0", root, &mut stats);
        collect_numstat(b"0\t0\t\0old.rs\0new.rs\0", root, &mut stats);
        collect_numstat(b"-\t-\timage.png\0", root, &mut stats);

        assert_eq!(
            stats.get(&root.join("src/a.rs")),
            Some(&DiffStat { added: 3, removed: 1 })
        );
        assert_eq!(stats.get(&root.join("new.rs")), Some(&DiffStat::default()));
        assert!(!stats.contains_key(&root.join("image.png")));
    }

    #[test]
    fn numstat_adds_staged_and_unstaged_lines() {
        let root = Path::new("repo");
        let mut stats = HashMap::new();
        collect_numstat(b"1\t0\ta.rs\0", root, &mut stats);
        collect_numstat(b"2\t4\ta.rs\0", root, &mut stats);

        assert_eq!(
            stats.get(&root.join("a.rs")),
            Some(&DiffStat { added: 3, removed: 4 })
        );
    }

    #[test]
    fn status_map_counts_lines_and_marks_folders() {
        // Git may be missing in stripped-down environments.
        if !Command::new("git")
            .arg("--version")
            .output()
            .is_ok_and(|out| out.status.success())
        {
            return;
        }
        let dir = temp_repo("status");
        assert!(git(&dir, &["init", "-q"]));
        assert!(git(&dir, &["config", "user.name", "Slate Tests"]));
        assert!(git(&dir, &["config", "user.email", "tests@example.com"]));
        assert!(git(&dir, &["config", "core.autocrlf", "false"]));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.rs"), "one\ntwo\n").unwrap();
        std::fs::write(dir.join("src/b.rs"), "keep\n").unwrap();
        assert!(git(&dir, &["add", "."]));
        assert!(git(&dir, &["commit", "-qm", "base"]));

        std::fs::write(dir.join("src/a.rs"), "one\nTWO\nthree\n").unwrap();
        std::fs::write(dir.join("src/new.rs"), "new\n").unwrap();

        let status = status_map(&dir);
        // Git resolves the short (8.3) form some temp paths use, so match by
        // the end of each path instead of the whole thing.
        let entry = |suffix: &str| {
            status
                .iter()
                .find(|(path, _)| path.ends_with(suffix))
                .map(|(_, change)| *change)
        };

        let a = entry("src/a.rs").unwrap();
        assert_eq!(a.marker, GitMarker::Modified);
        assert_eq!(a.stat, Some(DiffStat { added: 2, removed: 1 }));

        let new = entry("src/new.rs").unwrap();
        assert_eq!(new.marker, GitMarker::Untracked);
        assert_eq!(new.stat, None);

        let folder = entry("src").unwrap();
        assert_eq!(folder.marker, GitMarker::Modified);
        assert_eq!(folder.stat, None, "folders keep a marker, not line counts");
    }
}

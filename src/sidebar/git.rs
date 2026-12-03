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

/// Returns git status markers keyed by absolute path, including propagated
/// markers for ancestor directories up to the git root.
pub(crate) fn status_map(dir: &Path) -> HashMap<PathBuf, GitMarker> {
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

    let mut map: HashMap<PathBuf, GitMarker> = HashMap::new();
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
        insert_with_ancestors(&mut map, &root, path, marker);

        // Renames/copies: next entry is old path, we already marked new path.
        if x == b'R' || x == b'C' {
            let _ = parts.next();
        }
    }
    map
}

fn insert_with_ancestors(map: &mut HashMap<PathBuf, GitMarker>, root: &Path, path: PathBuf, marker: GitMarker) {
    map.entry(path.clone())
        .and_modify(|m| *m = m.merge(marker))
        .or_insert(marker);
    let mut cur = path.parent();
    while let Some(dir) = cur {
        map.entry(dir.to_path_buf())
            .and_modify(|m| *m = m.merge(marker))
            .or_insert(marker);
        if dir == root {
            break;
        }
        cur = dir.parent();
    }
}

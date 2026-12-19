//! `.harmusignore` support, layered on gitignore semantics.
//!
//! The `ignore` crate (what ripgrep uses) matches `.harmusignore` files as a
//! custom ignore filename alongside `.gitignore`, so search tools (glob,
//! grep, ls) honor both.

use ignore::{Walk, WalkBuilder};
use std::path::{Path, PathBuf};

/// The custom ignore filename Harmus reads in every walked directory.
pub const HARMUS_IGNORE: &str = ".harmusignore";

/// Build an ignore-aware directory walker rooted at `root`: honors
/// `.gitignore`, `.harmusignore`, and `.ignore`, skips `.git` and hidden
/// entries.
pub fn walker(root: &Path) -> Walk {
    WalkBuilder::new(root)
        .add_custom_ignore_filename(HARMUS_IGNORE)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .hidden(true)
        .build()
}

/// Collect files under `root` (relative paths) that pass ignore rules.
pub fn walk_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in walker(root) {
        match entry {
            Ok(e) if e.file_type().map(|t| t.is_file()).unwrap_or(false) => {
                let p = e.into_path();
                let rel = p.strip_prefix(root).map(|r| r.to_path_buf()).unwrap_or(p);
                out.push(rel);
            }
            _ => continue,
        }
    }
    out.sort();
    out
}

/// Read the ignore patterns that apply to a project root, for display.
pub fn harmusignore_patterns(project_root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = Some(project_root);
    while let Some(d) = cur {
        let p = d.join(HARMUS_IGNORE);
        if p.is_file() {
            if let Ok(text) = std::fs::read_to_string(&p) {
                for line in text.lines() {
                    let line = line.trim();
                    if !line.is_empty() && !line.starts_with('#') {
                        out.push(line.to_string());
                    }
                }
            }
        }
        cur = d.parent();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harmusignore_excludes_paths() {
        let dir = std::env::temp_dir().join(format!("harmus-ign-{}", crate::util::short_id()));
        std::fs::create_dir_all(dir.join("secrets")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join(".harmusignore"), "secrets/\n*.log\n").unwrap();
        std::fs::write(dir.join("secrets/key.txt"), "x").unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main(){}").unwrap();
        std::fs::write(dir.join("debug.log"), "log").unwrap();

        let files = walk_files(&dir);
        let names: Vec<String> = files
            .iter()
            .map(|f| f.to_string_lossy().to_string())
            .collect();
        assert!(names.contains(&"src/main.rs".to_string()));
        assert!(!names.iter().any(|n| n.contains("secrets")));
        assert!(!names.iter().any(|n| n.contains("log")));

        let patterns = harmusignore_patterns(&dir);
        assert!(patterns.contains(&"secrets/".to_string()));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}

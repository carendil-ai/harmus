//! Markdown context loading: `harmus.md` (the Harmus context file, like
//! CLAUDE.md for Claude), the other well-known `.md` files (`AGENTS.md`,
//! `SKILLS.md`, `PLUGINS.md`, ...), and everything under `.harmus/`.
//!
//! Resolution order (all deduped by canonical path):
//!  1. `~/.harmus/harmus.md` — global user instructions
//!  2. directory context, walking from the filesystem root down to the cwd
//!     (first match per directory): `harmus.override.md`, `harmus.md`,
//!     `AGENTS.md`, `CLAUDE.md`
//!  3. well-known extra `.md` files at the project root and cwd:
//!     AGENTS, SKILLS, PLUGINS, TEAM, TOOLS, REVIEW, TESTING, SECURITY
//!  4. `harmus.local.md` at the project root (personal, not committed)
//!  5. every `.md` under `.harmus/context/`, `.harmus/agents/`,
//!     `.harmus/skills/` and `.harmus/plugins/*/` (readme/docs)

use crate::util::{absolute, home_dir, path_key, strip_bom};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// One loaded context file.
#[derive(Debug, Clone)]
pub struct ContextFile {
    pub path: PathBuf,
    pub role: String,
    pub content: String,
}

/// Well-known context filenames beyond the primary context file.
pub const WELL_KNOWN_MD: &[&str] = &[
    "agents.md",
    "skills.md",
    "plugins.md",
    "team.md",
    "tools.md",
    "review.md",
    "testing.md",
    "security.md",
    "readme.md",
];

/// Primary context file candidates, in priority order per directory.
const PRIMARY_CANDIDATES: &[&str] = &[
    "harmus.override.md",
    "harmus.md",
    "harmus.MD",
    "AGENTS.md",
    "AGENTS.MD",
    "CLAUDE.md",
    "CLAUDE.MD",
];

/// Load every applicable context file for a working directory.
pub fn load_context_files(cwd: &Path) -> Vec<ContextFile> {
    let mut files: Vec<ContextFile> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    let project_root = crate::config::find_project_root(cwd);
    let cwd_abs = absolute(cwd);

    // 1. Global.
    push_file(
        &mut files,
        &mut seen,
        home_dir().join(".harmus").join("harmus.md"),
        "global",
    );

    // 2. Directory context, root → cwd.
    let mut ancestors: Vec<PathBuf> = Vec::new();
    let mut cur = Some(cwd_abs.as_path());
    while let Some(d) = cur {
        ancestors.push(d.to_path_buf());
        cur = d.parent();
    }
    for dir in ancestors.iter().rev() {
        for name in PRIMARY_CANDIDATES {
            let p = dir.join(name);
            if p.is_file() {
                push_file(&mut files, &mut seen, p, "directory");
                break;
            }
        }
    }

    // 3. Well-known extras at project root and cwd (once, not per
    // directory). Case-insensitive: AGENTS.md, agents.md, Agents.md all
    // match.
    for base in [project_root.clone(), cwd_abs.clone()] {
        let found = well_known_in_dir(&base);
        for (actual_name, path) in found {
            push_file(&mut files, &mut seen, path, format!("file:{actual_name}"));
        }
    }

    // 4. Local personal context at the project root.
    push_file(
        &mut files,
        &mut seen,
        project_root.join("harmus.local.md"),
        "local",
    );

    // 5. `.harmus/` markdown.
    let harmus_dir = project_root.join(".harmus");
    for sub in ["context", "agents", "skills"] {
        collect_md_dir(
            &mut files,
            &mut seen,
            &harmus_dir.join(sub),
            format!(".harmus/{sub}"),
        );
    }
    // Plugin docs under .harmus/plugins/<name>/*.md (max 2 each).
    if let Ok(entries) = std::fs::read_dir(harmus_dir.join("plugins")) {
        let mut plugin_dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.path())
            .collect();
        plugin_dirs.sort();
        for pd in plugin_dirs {
            let name = pd
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            collect_md_dir_limit(
                &mut files,
                &mut seen,
                &pd,
                format!(".harmus/plugins/{name}"),
                2,
            );
        }
    }

    files
}

/// Build the context section of the system prompt.
pub fn render_context(files: &[ContextFile]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let mut out = String::from("## Project context\n\nLoaded from your markdown context files. Later entries are more specific to this directory.\n\n");
    for f in files {
        out.push_str(&format!(
            "### {} ({})\n\n{}\n\n",
            f.path.display(),
            f.role,
            f.content.trim()
        ));
    }
    out
}

/// Well-known filenames present in a directory, case-insensitively matched.
fn well_known_in_dir(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if WELL_KNOWN_MD.contains(&lower.as_str()) && entry.path().is_file() {
            out.push((lower, entry.path()));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn push_file(
    files: &mut Vec<ContextFile>,
    seen: &mut BTreeSet<String>,
    path: PathBuf,
    role: impl Into<String>,
) {
    if !path.is_file() {
        return;
    }
    let key = path_key(&path);
    if !seen.insert(key) {
        return;
    }
    let content = match std::fs::read_to_string(&path) {
        Ok(text) => strip_bom(&text).to_string(),
        Err(_) => return,
    };
    if content.trim().is_empty() {
        return;
    }
    files.push(ContextFile {
        path,
        role: role.into(),
        content,
    });
}

fn collect_md_dir(
    files: &mut Vec<ContextFile>,
    seen: &mut BTreeSet<String>,
    dir: &Path,
    role: String,
) {
    collect_md_dir_limit(files, seen, dir, role, usize::MAX);
}

fn collect_md_dir_limit(
    files: &mut Vec<ContextFile>,
    seen: &mut BTreeSet<String>,
    dir: &Path,
    role: String,
    limit: usize,
) {
    let mut paths: Vec<PathBuf> = match walk_md(dir) {
        Some(v) => v,
        None => return,
    };
    paths.sort();
    let mut added = 0;
    for p in paths {
        if added >= limit {
            break;
        }
        let before = files.len();
        push_file(files, seen, p, role.clone());
        if files.len() > before {
            added += 1;
        }
    }
}

fn walk_md(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries = match std::fs::read_dir(&d) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if p.is_dir() {
                if name == ".git" || name == "node_modules" || name == "target" {
                    continue;
                }
                stack.push(p);
            } else if name.ends_with(".md") {
                out.push(p);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_harmus_md_and_well_known() {
        let dir = std::env::temp_dir().join(format!("harmus-ctx-{}", crate::util::short_id()));
        std::fs::create_dir_all(dir.join(".harmus/context")).unwrap();
        std::fs::write(dir.join("harmus.md"), "# Project\nUse tabs.").unwrap();
        std::fs::write(dir.join("AGENTS.md"), "# Agents\nTwo reviewers.").unwrap();
        std::fs::write(dir.join("SKILLS.md"), "# Skills\nSee docs/.").unwrap();
        std::fs::write(dir.join(".harmus/context/extra.md"), "Extra rules.").unwrap();

        let files = load_context_files(&dir);
        let roles: Vec<String> = files.iter().map(|f| f.role.clone()).collect();
        assert!(roles.contains(&"directory".to_string()));
        assert!(roles.contains(&"file:agents.md".to_string()));
        assert!(roles.contains(&"file:skills.md".to_string()));
        assert!(roles.iter().any(|r| r.starts_with(".harmus/")));

        let rendered = render_context(&files);
        assert!(rendered.contains("Use tabs."));
        assert!(rendered.contains("Extra rules."));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn primary_priority_prefers_override() {
        let dir = std::env::temp_dir().join(format!("harmus-ctx-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("harmus.md"), "base").unwrap();
        std::fs::write(dir.join("harmus.override.md"), "override").unwrap();
        let files = load_context_files(&dir);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].content, "override");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn child_dir_inherits_parent_harmus_md_once() {
        let root = std::env::temp_dir().join(format!("harmus-ctx-{}", crate::util::short_id()));
        let child = root.join("pkg/src");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::write(root.join("harmus.md"), "parent instructions").unwrap();
        let files = load_context_files(&child);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].content, "parent instructions");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

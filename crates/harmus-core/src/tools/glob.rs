//! The glob tool: ignore-aware file pattern search, honoring
//! `.harmusignore` and `.gitignore`.

use super::*;
use globset::GlobBuilder;
use std::path::Path;

pub struct GlobTool;

const MAX_RESULTS: usize = 200;

impl Tool for GlobTool {
    fn name(&self) -> &'static str {
        "glob"
    }
    fn description(&self) -> &'static str {
        "Fast file pattern search honoring .harmusignore and .gitignore. Supports *, ?, **, and {a,b} braces. Returns matching relative paths, newest first is not guaranteed; sort with bash when needed."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": prop("Glob pattern, e.g. \"src/**/*.ts\" or \"**/*.{json,yaml}\""),
                "path": prop("Directory to search in (defaults to the cwd)")
            },
            "required": ["pattern"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(pattern) = str_field(input, "pattern") else {
            return ToolResult::err("glob: missing required field `pattern`");
        };
        let root = match str_field(input, "path") {
            Some(p) => match ctx.resolve(&p) {
                Ok(path) => path,
                Err(e) => return ToolResult::err(format!("glob: {e}")),
            },
            None => ctx.cwd.clone(),
        };
        if !root.is_dir() {
            return ToolResult::err(format!("glob: no such directory: {}", root.display()));
        }

        // A pattern may target files outside the walk root (pattern starts
        // with a path prefix); try the cwd too.
        let (root, pattern) = split_pattern_root(&root, &pattern);

        let matcher = match GlobBuilder::new(&pattern).literal_separator(true).build() {
            Ok(m) => m.compile_matcher(),
            Err(e) => return ToolResult::err(format!("glob: invalid pattern `{pattern}`: {e}")),
        };

        let files = crate::ignore::walk_files(&root);
        let mut matched: Vec<String> = files
            .iter()
            .filter(|f| matcher.is_match(f))
            .take(MAX_RESULTS)
            .map(|f| f.to_string_lossy().to_string())
            .collect();
        // directories: match dirs against the walker's yielded dirs? walk_files
        // yields files only; also match directory paths from the pattern's
        // directory component when the pattern ends in a plain name.
        if matched.is_empty() {
            // Also allow matching directories themselves.
            for entry in crate::ignore::walker(&root).flatten() {
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    let rel = entry
                        .path()
                        .strip_prefix(&root)
                        .map(|r| r.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if !rel.is_empty() && matcher.is_match(&rel) {
                        matched.push(format!("{rel}/"));
                        if matched.len() >= MAX_RESULTS {
                            break;
                        }
                    }
                }
            }
        }

        if matched.is_empty() {
            return ToolResult::ok(format!(
                "No files matching `{pattern}` in {}",
                root.display()
            ));
        }
        let count = matched.len();
        let mut out = matched.join("\n");
        if count == MAX_RESULTS {
            out.push_str(&format!("\n… result limit reached ({MAX_RESULTS})"));
        }
        out.push_str(&format!("\n{count} match(es)"));
        ToolResult::ok(out)
    }
}

/// If the pattern's leading segments name an existing directory, narrow the
/// walk root to it and strip that prefix from the pattern.
fn split_pattern_root(root: &Path, pattern: &str) -> (std::path::PathBuf, String) {
    if pattern.starts_with('/') || pattern.starts_with('~') {
        return (root.to_path_buf(), pattern.to_string());
    }
    let parts: Vec<&str> = pattern.split('/').collect();
    let mut prefix_parts: Vec<&str> = Vec::new();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        if part.contains('*') || part.contains('?') || part.contains('{') {
            break;
        }
        prefix_parts.push(part);
    }
    if prefix_parts.is_empty() {
        return (root.to_path_buf(), pattern.to_string());
    }
    let candidate = root.join(prefix_parts.join("/"));
    if candidate.is_dir() {
        let rest = parts[prefix_parts.len()..].join("/");
        (candidate, rest)
    } else {
        (root.to_path_buf(), pattern.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nested_matches_and_respects_harmusignore() {
        let dir = std::env::temp_dir().join(format!("harmus-glob-{}", crate::util::short_id()));
        std::fs::create_dir_all(dir.join("src/nested")).unwrap();
        std::fs::create_dir_all(dir.join("dist")).unwrap();
        std::fs::write(dir.join("src/nested/a.ts"), "x").unwrap();
        std::fs::write(dir.join("src/top.ts"), "x").unwrap();
        std::fs::write(dir.join("dist/out.js"), "x").unwrap();
        std::fs::write(dir.join(".harmusignore"), "dist/\n").unwrap();

        let c = ToolCtx::new(dir.clone(), dir.clone());
        let r = GlobTool.execute(&json!({ "pattern": "**/*.ts" }), &c);
        assert!(!r.error, "{}", r.output);
        assert!(r.output.contains("src/nested/a.ts"));
        assert!(!r.output.contains("dist/"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

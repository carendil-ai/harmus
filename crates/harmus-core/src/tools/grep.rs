//! The grep tool: regex content search honoring `.harmusignore` and
//! `.gitignore`, with `file:line: text` output.

use super::*;
use regex::Regex;
use std::io::{BufRead, BufReader};

pub struct GrepTool;

const MAX_MATCHES: usize = 200;

impl Tool for GrepTool {
    fn name(&self) -> &'static str {
        "grep"
    }
    fn description(&self) -> &'static str {
        "Search file contents with a regular expression, honoring .harmusignore and .gitignore. Output is `path:line: text` (relative paths). Supports a glob filter for filenames."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": prop("Regular expression to search for (Rust regex syntax)"),
                "path": prop("Directory or file to search in (defaults to the cwd)"),
                "glob": prop("Optional glob filter for filenames, e.g. \"*.ts\""),
                "ignore_case": { "type": "boolean", "description": "Case-insensitive search" }
            },
            "required": ["pattern"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(pattern) = str_field(input, "pattern") else {
            return ToolResult::err("grep: missing required field `pattern`");
        };
        let ignore_case = input
            .get("ignore_case")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let regex = Regex::new(&pattern).or_else(|e| {
            if ignore_case {
                Regex::new(&format!("(?i){pattern}"))
            } else {
                Err(e)
            }
        });
        let regex = match regex {
            Ok(r) => r,
            Err(e) => return ToolResult::err(format!("grep: invalid regex `{pattern}`: {e}")),
        };

        let glob_filter = match str_field(input, "glob") {
            Some(g) => match globset::GlobBuilder::new(&g)
                .literal_separator(true)
                .build()
            {
                Ok(m) => Some(m.compile_matcher()),
                Err(e) => return ToolResult::err(format!("grep: invalid glob `{g}`: {e}")),
            },
            None => None,
        };

        let target = match str_field(input, "path") {
            Some(p) => match ctx.resolve(&p) {
                Ok(path) => path,
                Err(e) => return ToolResult::err(format!("grep: {e}")),
            },
            None => ctx.cwd.clone(),
        };

        if target.is_file() {
            let matches = grep_file(
                &target,
                &regex,
                glob_filter.as_ref(),
                target.parent().unwrap_or(ctx.cwd.as_path()),
                MAX_MATCHES,
            )
            .unwrap_or_default();
            return finish(matches, target.display().to_string());
        }
        if !target.is_dir() {
            return ToolResult::err(format!(
                "grep: no such file or directory: {}",
                target.display()
            ));
        }

        let files = crate::ignore::walk_files(&target);
        let mut matches = Vec::new();
        'outer: for rel in files {
            if let Some(g) = &glob_filter {
                let file_name = rel
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                if !g.is_match(&rel) && !g.is_match(file_name.as_str()) {
                    continue;
                }
            }
            let abs = target.join(&rel);
            if let Some(found) = grep_file(
                &abs,
                &regex,
                None,
                &target,
                MAX_MATCHES.saturating_sub(matches.len()).min(MAX_MATCHES),
            ) {
                matches.extend(found);
                if matches.len() >= MAX_MATCHES {
                    break 'outer;
                }
            }
        }
        finish(matches, target.display().to_string())
    }
}

fn finish(matches: Vec<String>, root_display: String) -> ToolResult {
    if matches.is_empty() {
        return ToolResult::ok(format!("No matches under {root_display}"));
    }
    let truncated = matches.len() >= MAX_MATCHES;
    let count = matches.len();
    let mut out = matches.join("\n");
    if truncated {
        out.push_str(&format!("\n… result limit reached ({MAX_MATCHES})"));
    }
    out.push_str(&format!("\n{count} match(es)"));
    ToolResult::ok(out)
}

/// Grep one file; returns `relative:line: text` entries.
fn grep_file(
    abs: &std::path::Path,
    regex: &Regex,
    glob_filter: Option<&globset::GlobMatcher>,
    root: &std::path::Path,
    limit: usize,
) -> Option<Vec<String>> {
    let name = abs
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if let Some(g) = glob_filter {
        if !g.is_match(&name) && !g.is_match(abs.to_string_lossy().as_ref()) {
            return None;
        }
    }
    // Skip obviously binary files fast (extension-based heuristic).
    if let Some(ext) = abs.extension().and_then(|e| e.to_str()) {
        if matches!(
            ext,
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "pdf"
                | "zip"
                | "gz"
                | "tar"
                | "exe"
                | "dll"
                | "so"
                | "wasm"
                | "ico"
                | "woff"
                | "woff2"
                | "ttf"
                | "otf"
        ) {
            return None;
        }
    }
    let file = std::fs::File::open(abs).ok()?;
    let rel = abs
        .strip_prefix(root)
        .map(|r| r.to_path_buf())
        .unwrap_or_else(|_| abs.to_path_buf());
    let mut out = Vec::new();
    let reader = BufReader::new(file);
    for (i, line) in reader.lines().enumerate() {
        let Ok(line) = line else { break };
        if line.contains('\0') {
            return None; // binary
        }
        if regex.is_match(&line) {
            out.push(format!("{}:{}: {}", rel.display(), i + 1, line.trim()));
            if out.len() >= limit {
                break;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greps_with_ignore_rules() {
        let dir = std::env::temp_dir().join(format!("harmus-grep-{}", crate::util::short_id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("vendored")).unwrap();
        std::fs::write(dir.join("src/a.ts"), "const needle = 1;").unwrap();
        std::fs::write(dir.join("vendored/b.ts"), "needle").unwrap();
        std::fs::write(dir.join(".harmusignore"), "vendored/\n").unwrap();

        let c = ToolCtx::new(dir.clone(), dir.clone());
        let r = GrepTool.execute(&json!({ "pattern": "needle" }), &c);
        assert!(!r.error, "{}", r.output);
        assert!(r.output.contains("src/a.ts:1"));
        assert!(!r.output.contains("vendored"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

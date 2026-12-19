//! The ls tool: directory listing that respects ignore rules.

use super::*;

pub struct LsTool;

const MAX_ENTRIES: usize = 500;

impl Tool for LsTool {
    fn name(&self) -> &'static str {
        "ls"
    }
    fn description(&self) -> &'static str {
        "List a directory's entries with type and size, honoring .harmusignore and .gitignore. Directories end with '/'."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": prop("Directory to list (defaults to the cwd)")
            },
            "required": []
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let target = match str_field(input, "path") {
            Some(p) => match ctx.resolve(&p) {
                Ok(path) => path,
                Err(e) => return ToolResult::err(format!("grep: {e}")),
            },
            None => ctx.cwd.clone(),
        };
        if !target.exists() {
            return ToolResult::err(format!("ls: no such directory: {}", target.display()));
        }
        if !target.is_dir() {
            return ToolResult::err(format!("ls: {} is not a directory", target.display()));
        }

        // Honor ignore rules for immediate children.
        let mut entries: Vec<(String, bool, u64)> = Vec::new();
        for entry in crate::ignore::walker(&target).flatten() {
            let depth = entry.depth();
            if depth != 1 {
                continue; // only immediate children
            }
            let ft = entry.file_type().unwrap();
            let name = entry.file_name().to_string_lossy().to_string();
            let size = if ft.is_file() {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };
            entries.push((name, ft.is_dir(), size));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));

        if entries.is_empty() {
            return ToolResult::ok(format!("(empty directory {})", target.display()));
        }
        let count = entries.len();
        let mut out = String::new();
        for (name, is_dir, size) in entries.iter().take(MAX_ENTRIES) {
            if *is_dir {
                out.push_str(&format!("{name}/\n"));
            } else {
                out.push_str(&format!("{name} ({})\n", crate::util::format_size(*size)));
            }
        }
        if count > MAX_ENTRIES {
            out.push_str(&format!("… {} more\n", count - MAX_ENTRIES));
        }
        out.push_str(&format!("({count} entries in {})", target.display()));
        ToolResult::ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_children_with_ignore() {
        let dir = std::env::temp_dir().join(format!("harmus-ls-{}", crate::util::short_id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("junk")).unwrap();
        std::fs::write(dir.join("README.md"), "readme").unwrap();
        std::fs::write(dir.join(".harmusignore"), "junk/\n").unwrap();

        let c = ToolCtx::new(dir.clone(), dir.clone());
        let r = LsTool.execute(&json!({}), &c);
        assert!(!r.error, "{}", r.output);
        assert!(r.output.contains("src/"));
        assert!(r.output.contains("README.md"));
        assert!(!r.output.contains("junk"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

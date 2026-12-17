//! The write tool: create or overwrite files.

use super::*;

pub struct WriteTool;

impl Tool for WriteTool {
    fn name(&self) -> &'static str {
        "write"
    }
    fn description(&self) -> &'static str {
        "Create or overwrite a file with the given content. Parent directories are created as needed. Prefer edit for changes to existing files."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": prop("Path of the file to write (relative to the cwd or absolute)"),
                "content": prop("Full file content to write")
            },
            "required": ["path", "content"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(path) = str_field(input, "path") else {
            return ToolResult::err("write: missing required field `path`");
        };
        let Some(content) = str_field(input, "content") else {
            return ToolResult::err("write: missing required field `content`");
        };
        let path = resolve_path(&path, &ctx.cwd);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
                return ToolResult::err(format!("write: cannot create parent dir for {}", path.display()));
            }
        }
        if path.is_dir() {
            return ToolResult::err(format!("write: {} is a directory", path.display()));
        }
        match std::fs::write(&path, content.as_bytes()) {
            Ok(_) => ToolResult::ok(format!(
                "Wrote {} to {} ({} lines)",
                crate::util::format_size(content.len() as u64),
                path.display(),
                content.lines().count()
            )),
            Err(e) => ToolResult::err(format!("write: failed to write {}: {e}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn writes_creates_parents() {
        let dir = std::env::temp_dir().join(format!("harmus-write-{}", crate::util::short_id()));
        let c = ToolCtx { cwd: dir.clone(), root: dir.clone(), cancel: Arc::new(AtomicBool::new(false)), env: vec![] };
        let r = WriteTool.execute(&json!({ "path": "nested/deep/file.txt", "content": "hello" }), &c);
        assert!(!r.error, "{}", r.output);
        assert_eq!(std::fs::read_to_string(dir.join("nested/deep/file.txt")).unwrap(), "hello");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

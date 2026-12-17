//! The edit tool: exact-string replacement with occurrence checking, the
//! way the upstream coding-agent's edit tool works.

use super::*;

pub struct EditTool;

impl Tool for EditTool {
    fn name(&self) -> &'static str {
        "edit"
    }
    fn description(&self) -> &'static str {
        "Edit a file by replacing an exact string. The old_string must match exactly once unless replace_all is true. To create a file use write; to see the current content use read first."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": prop("Path of the file to edit"),
                "old_string": prop("Exact text to replace (must match once, or everywhere with replace_all)"),
                "new_string": prop("Replacement text"),
                "replace_all": { "type": "boolean", "description": "Replace every occurrence instead of requiring a unique match" }
            },
            "required": ["path", "old_string", "new_string"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(path) = str_field(input, "path") else {
            return ToolResult::err("edit: missing required field `path`");
        };
        let Some(old_string) = str_field(input, "old_string") else {
            return ToolResult::err("edit: missing required field `old_string`");
        };
        let Some(new_string) = str_field(input, "new_string") else {
            return ToolResult::err("edit: missing required field `new_string`");
        };
        if old_string.is_empty() {
            return ToolResult::err("edit: old_string must not be empty (use write for new files)");
        }
        let replace_all = input.get("replace_all").and_then(Value::as_bool).unwrap_or(false);

        let path = resolve_path(&path, &ctx.cwd);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => return ToolResult::err(format!("edit: cannot read {}: {e}", path.display())),
        };

        let occurrences = text.matches(&old_string).count();
        if occurrences == 0 {
            return ToolResult::err(format!(
                "edit: old_string not found in {} — read the file and copy the text exactly, including indentation",
                path.display()
            ));
        }
        if occurrences > 1 && !replace_all {
            return ToolResult::err(format!(
                "edit: old_string appears {occurrences} times in {} — include surrounding context to make it unique, or pass replace_all: true",
                path.display()
            ));
        }

        let new_text = if replace_all {
            text.replace(&old_string, &new_string)
        } else {
            text.replacen(&old_string, &new_string, 1)
        };
        if let Err(e) = std::fs::write(&path, new_text.as_bytes()) {
            return ToolResult::err(format!("edit: failed to write {}: {e}", path.display()));
        }
        ToolResult::ok(format!(
            "Edited {}: replaced {} occurrence{} of the old string",
            path.display(),
            if replace_all { occurrences } else { 1 },
            if (replace_all && occurrences > 1) || (!replace_all && false) { "s" } else { "" }
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn setup() -> (std::path::PathBuf, ToolCtx) {
        let dir = std::env::temp_dir().join(format!("harmus-edit-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = ToolCtx { cwd: dir.clone(), root: dir.clone(), cancel: Arc::new(AtomicBool::new(false)), env: vec![] };
        (dir, c)
    }

    #[test]
    fn replaces_unique_match() {
        let (dir, c) = setup();
        std::fs::write(dir.join("f.txt"), "one two three").unwrap();
        let r = EditTool.execute(&json!({ "path": "f.txt", "old_string": "two", "new_string": "TWO" }), &c);
        assert!(!r.error, "{}", r.output);
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "one TWO three");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_ambiguous_match() {
        let (dir, c) = setup();
        std::fs::write(dir.join("f.txt"), "na na").unwrap();
        let r = EditTool.execute(&json!({ "path": "f.txt", "old_string": "na", "new_string": "x" }), &c);
        assert!(r.error);
        assert!(r.output.contains("2 times"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn replace_all_works() {
        let (dir, c) = setup();
        std::fs::write(dir.join("f.txt"), "na na").unwrap();
        let r = EditTool.execute(&json!({ "path": "f.txt", "old_string": "na", "new_string": "x", "replace_all": true }), &c);
        assert!(!r.error, "{}", r.output);
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "x x");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

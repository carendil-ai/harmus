//! The apply_patch tool: apply a unified diff to one or more files, with
//! workspace checks, validation before any write, atomic writes, and change
//! tracking.

use super::*;
use crate::patch::{apply_hunks, parse};

pub struct ApplyPatchTool;

impl Tool for ApplyPatchTool {
    fn name(&self) -> &'static str {
        "apply_patch"
    }
    fn description(&self) -> &'static str {
        "Apply a unified diff (---/+++/@@) to one or more files in one call. Supports creating files (--- /dev/null), deleting them (+++ /dev/null), and multiple hunks. All hunks are validated before anything is written. Use read first so line numbers and context are exact."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "patch": prop("Unified diff text, including ---, +++, and @@ hunk headers"),
                "force": { "type": "boolean", "description": "Overwrite files with uncommitted git changes that were not read in this session" }
            },
            "required": ["patch"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(patch_text) = str_field(input, "patch") else {
            return ToolResult::err("apply_patch: missing required field `patch`");
        };
        let force = bool_field(input, "force");
        let files = match parse(&patch_text) {
            Ok(files) => files,
            Err(e) => return ToolResult::err(e),
        };

        struct Pending {
            path: std::path::PathBuf,
            before: Option<String>,
            after: Option<String>,
            action: &'static str,
            added: usize,
            removed: usize,
        }

        let mut pending: Vec<Pending> = Vec::new();
        for file in &files {
            let rel = match file.path() {
                Ok(rel) => rel.to_string(),
                Err(e) => return ToolResult::err(e),
            };
            let path = match ctx.resolve(&rel) {
                Ok(path) => path,
                Err(e) => return ToolResult::err(format!("apply_patch: {e}")),
            };
            if let Err(e) = ctx.ensure_write_allowed(&path, force) {
                return ToolResult::err(format!("apply_patch: {e}"));
            }
            let before = std::fs::read_to_string(&path).ok();
            if file.is_new() && before.as_deref().map(|b| !b.is_empty()).unwrap_or(false) {
                return ToolResult::err(format!(
                    "apply_patch: cannot create `{rel}`: it already exists and is not empty"
                ));
            }
            if !file.is_new() && before.is_none() {
                return ToolResult::err(format!("apply_patch: cannot read `{rel}`"));
            }
            let original = before.clone().unwrap_or_default();
            let applied = match apply_hunks(&original, &file.hunks, file.no_final_newline) {
                Ok(applied) => applied,
                Err(e) => return ToolResult::err(format!("apply_patch: `{rel}`: {e}")),
            };
            if file.is_delete() {
                if !applied.text.trim().is_empty() {
                    return ToolResult::err(format!(
                        "apply_patch: refusing to delete `{rel}`: the patch leaves {} byte(s) behind",
                        applied.text.len()
                    ));
                }
                pending.push(Pending {
                    path,
                    before,
                    after: None,
                    action: "deleted",
                    added: 0,
                    removed: applied.removed,
                });
            } else {
                let action = if file.is_new() { "created" } else { "updated" };
                pending.push(Pending {
                    path,
                    before,
                    after: Some(applied.text),
                    action,
                    added: applied.added,
                    removed: applied.removed,
                });
            }
        }

        let mut lines = Vec::new();
        for item in &pending {
            let result = match &item.after {
                Some(after) => crate::util::write_atomic(&item.path, after.as_bytes())
                    .map_err(|e| format!("cannot write {}: {e}", item.path.display())),
                None => std::fs::remove_file(&item.path)
                    .map_err(|e| format!("cannot delete {}: {e}", item.path.display())),
            };
            if let Err(e) = result {
                let mut out = lines.join("\n");
                out.push_str(&format!("\napply_patch: {e}"));
                return ToolResult::err(out);
            }
            ctx.record_change(
                &item.path,
                item.action,
                "apply_patch",
                item.before.as_deref(),
                item.after.as_deref(),
            );
            lines.push(format!(
                "{} {} (+{} -{})",
                item.action,
                item.path.display(),
                item.added,
                item.removed
            ));
        }
        lines.push(format!("{} file(s) changed", pending.len()));
        ToolResult::ok(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (std::path::PathBuf, ToolCtx) {
        let dir = std::env::temp_dir().join(format!("harmus-apatch-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.clone(), ToolCtx::new(dir.clone(), dir))
    }

    #[test]
    fn updates_creates_and_deletes() {
        let (dir, ctx) = setup();
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();

        let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n one\n-two\n+TWO\n--- /dev/null\n+++ b/b.txt\n@@ -0,0 +1,1 @@\n+new file\n";
        let r = ApplyPatchTool.execute(&json!({ "patch": patch }), &ctx);
        assert!(!r.error, "{}", r.output);
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "one\nTWO\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("b.txt")).unwrap(),
            "new file\n"
        );

        let delete = "--- a/b.txt\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-new file\n";
        let r = ApplyPatchTool.execute(&json!({ "patch": delete }), &ctx);
        assert!(!r.error, "{}", r.output);
        assert!(!dir.join("b.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_hunk_writes_nothing() {
        let (dir, ctx) = setup();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1,1 +1,1 @@\n-missing\n+new\n--- /dev/null\n+++ b/b.txt\n@@ -0,0 +1,1 @@\n+x\n";
        let r = ApplyPatchTool.execute(&json!({ "patch": patch }), &ctx);
        assert!(r.error);
        assert!(!dir.join("b.txt").exists());
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_escaping_paths() {
        let (dir, ctx) = setup();
        let patch = "--- /dev/null\n+++ b/../escape.txt\n@@ -0,0 +1,1 @@\n+x\n";
        let r = ApplyPatchTool.execute(&json!({ "patch": patch }), &ctx);
        assert!(r.error);
        assert!(r.output.contains("outside the workspace") || r.output.contains("escapes"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

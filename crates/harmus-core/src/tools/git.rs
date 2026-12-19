//! The git tool: read-only repository inspection (status, diff, branch,
//! log, show, summary) plus the session's own change list.

use super::*;

pub struct GitTool;

impl Tool for GitTool {
    fn name(&self) -> &'static str {
        "git"
    }
    fn description(&self) -> &'static str {
        "Inspect the git repository: status, diff, branch, log, show, summary, or changes made in this session. Read-only: it never commits, pushes, resets, or discards changes."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["status", "diff", "branch", "log", "show", "summary", "changes"],
                    "description": "What to inspect (default: status)"
                },
                "path": prop("Limit diff/log to this path"),
                "staged": { "type": "boolean", "description": "For diff: show the staged diff" },
                "stat": { "type": "boolean", "description": "For diff: show a stat summary instead of the patch" },
                "limit": { "type": "number", "description": "For log: number of commits (default 20)" },
                "rev": prop("For show: revision to display (default HEAD)")
            },
            "required": []
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let action = str_field(input, "action").unwrap_or_else(|| "status".into());
        let cwd = &ctx.cwd;
        let path = match str_field(input, "path") {
            Some(raw) => match ctx.resolve(&raw) {
                Ok(path) => Some(path.to_string_lossy().to_string()),
                Err(e) => return ToolResult::err(format!("git: {e}")),
            },
            None => None,
        };

        if action == "changes" {
            let Some(session) = &ctx.session else {
                return ToolResult::ok("no session changes recorded");
            };
            let changes = session.changes();
            if changes.is_empty() {
                return ToolResult::ok("no files changed in this session");
            }
            let mut out = String::new();
            for change in changes {
                out.push_str(&format!(
                    "{} {} ({})\n",
                    change.action, change.path, change.tool
                ));
            }
            return ToolResult::ok(out);
        }

        if crate::git::repo_root(cwd).is_none() {
            return ToolResult::err(format!(
                "git: {} is not inside a git repository",
                cwd.display()
            ));
        }

        let result = match action.as_str() {
            "status" | "summary" => {
                crate::git::summary(cwd).ok_or_else(|| "git: status failed".to_string())
            }
            "diff" => crate::git::diff(
                cwd,
                bool_field(input, "staged"),
                path.as_deref(),
                bool_field(input, "stat"),
            )
            .map(|d| {
                if d.trim().is_empty() {
                    "(no changes)".to_string()
                } else {
                    d
                }
            }),
            "branch" => {
                let current = crate::git::branch(cwd).unwrap_or_else(|| "(detached HEAD)".into());
                crate::git::branches(cwd).map(|branches| {
                    let mut out = format!("current: {current}\n");
                    for branch in branches {
                        out.push_str(&format!("  {branch}\n"));
                    }
                    out
                })
            }
            "log" => {
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
                crate::git::log(cwd, limit, path.as_deref())
            }
            "show" => {
                let rev = str_field(input, "rev").unwrap_or_else(|| "HEAD".into());
                crate::git::show(cwd, &rev)
            }
            other => return ToolResult::err(format!("git: unknown action `{other}`")),
        };
        match result {
            Ok(out) => ToolResult::ok(crate::util::truncate_str(&out, 40 * 1024)),
            Err(e) => ToolResult::err(format!("git: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> (std::path::PathBuf, ToolCtx) {
        let dir = std::env::temp_dir().join(format!("harmus-gittool-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::git::git(&dir, &["init", "-q"]).unwrap();
        crate::git::git(&dir, &["config", "user.email", "t@example.com"]).unwrap();
        crate::git::git(&dir, &["config", "user.name", "T"]).unwrap();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        crate::git::git(&dir, &["add", "."]).unwrap();
        crate::git::git(&dir, &["commit", "-q", "-m", "init"]).unwrap();
        (dir.clone(), ToolCtx::new(dir.clone(), dir))
    }

    #[test]
    fn reports_status_and_diff() {
        let (dir, ctx) = repo();
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        let status = GitTool.execute(&json!({ "action": "status" }), &ctx);
        assert!(!status.error, "{}", status.output);
        assert!(status.output.contains("a.txt"));

        let diff = GitTool.execute(&json!({ "action": "diff" }), &ctx);
        assert!(!diff.error);
        assert!(diff.output.contains("-one") && diff.output.contains("+two"));

        let branch = GitTool.execute(&json!({ "action": "branch" }), &ctx);
        assert!(!branch.error);
        assert!(branch.output.contains("current:"));

        let log = GitTool.execute(&json!({ "action": "log", "limit": 5 }), &ctx);
        assert!(!log.error);
        assert!(log.output.contains("init"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn non_repo_is_an_error() {
        let dir = std::env::temp_dir().join(format!("harmus-nogit-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = ToolCtx::new(dir.clone(), dir.clone());
        let r = GitTool.execute(&json!({ "action": "status" }), &ctx);
        assert!(r.error);
        assert!(r.output.contains("not inside a git repository"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

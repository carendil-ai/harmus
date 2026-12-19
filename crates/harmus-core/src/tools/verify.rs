//! The verify tool: run the project's compile/lint checks and record the
//! result on the session.

use super::*;
use std::time::Duration;

pub struct VerifyTool;

impl Tool for VerifyTool {
    fn name(&self) -> &'static str {
        "verify"
    }
    fn description(&self) -> &'static str {
        "Run the project's checks (cargo check, tsc, ruff, go vet, or verify.commands) and return a structured report. Call this after changing code; do not claim success if it fails."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "timeout": { "type": "number", "description": "Timeout per command in seconds" }
            },
            "required": []
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let profile = crate::verify::detect(&ctx.root, &ctx.config.verify);
        let timeout = input
            .get("timeout")
            .and_then(Value::as_f64)
            .filter(|t| *t > 0.0)
            .map(|t| t.clamp(1.0, 86_400.0))
            .unwrap_or(ctx.config.verify.timeout_secs as f64);
        let report = crate::verify::run_verification(
            &profile,
            &ctx.cwd,
            &ctx.cancel,
            Duration::from_secs_f64(timeout),
        );
        if let Some(session) = &ctx.session {
            session.record_verification(&report);
        }
        let rendered = report.render();
        if report.skipped {
            ToolResult::ok(format!(
                "{rendered}\nNo verification commands apply to this project; state clearly that the change is unverified."
            ))
        } else if report.ok {
            ToolResult::ok(rendered)
        } else {
            ToolResult::err(rendered)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_projects_say_so() {
        let dir =
            std::env::temp_dir().join(format!("harmus-verifytool-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = ToolCtx::new(dir.clone(), dir.clone());
        let r = VerifyTool.execute(&json!({}), &ctx);
        assert!(!r.error, "{}", r.output);
        assert!(r.output.contains("No verification commands"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

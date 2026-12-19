//! The diagnostics tool: structured compiler and linter output.

use super::*;
use std::time::Duration;

pub struct DiagnosticsTool;

impl Tool for DiagnosticsTool {
    fn name(&self) -> &'static str {
        "diagnostics"
    }
    fn description(&self) -> &'static str {
        "Run the project's compiler or linter and return structured diagnostics (file:line:col, severity, code, message). Uses cargo check for Rust, tsc for TypeScript, ruff for Python, go vet for Go."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {},
            "required": []
        })
    }

    fn execute(&self, _input: &Value, ctx: &ToolCtx) -> ToolResult {
        let profile = crate::verify::detect(&ctx.root, &ctx.config.verify);
        let timeout = Duration::from_secs(ctx.config.verify.timeout_secs.clamp(10, 86_400));
        match crate::diagnostics::run(&profile, &ctx.cwd, &ctx.cancel, timeout) {
            Ok(report) => {
                let rendered = crate::diagnostics::render(&report);
                if report.ok && report.diagnostics.is_empty() {
                    ToolResult::ok(rendered)
                } else if report.diagnostics.iter().any(|d| d.severity == "error") {
                    ToolResult::err(rendered)
                } else {
                    ToolResult::ok(rendered)
                }
            }
            Err(e) => ToolResult::err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_project_reports_a_clear_error() {
        let dir = std::env::temp_dir().join(format!("harmus-diag-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = ToolCtx::new(dir.clone(), dir.clone());
        let r = DiagnosticsTool.execute(&json!({}), &ctx);
        assert!(r.error);
        assert!(r.output.contains("no compiler or linter detected"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

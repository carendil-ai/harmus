//! The test tool: run the project's tests and report structured results.

use super::*;
use std::time::Duration;

pub struct TestTool;

impl Tool for TestTool {
    fn name(&self) -> &'static str {
        "test"
    }
    fn description(&self) -> &'static str {
        "Run the project's test command and return pass/fail counts, failure names, and output. Detects cargo test, bun/npm test, pytest, and go test. Use `filter` to narrow to one test."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "filter": prop("Only run tests matching this name"),
                "timeout": { "type": "number", "description": "Timeout in seconds (default from verify.timeoutSecs)" }
            },
            "required": []
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let profile = crate::verify::detect(&ctx.root, &ctx.config.verify);
        if profile.test_commands.is_empty() {
            return ToolResult::err(format!(
                "test: no test command detected for this {} project; configure verify.testCommands in .harmus/settings.json",
                profile.kind.as_str()
            ));
        }
        let timeout = input
            .get("timeout")
            .and_then(Value::as_f64)
            .filter(|t| *t > 0.0)
            .map(|t| t.clamp(1.0, 86_400.0))
            .unwrap_or(ctx.config.verify.timeout_secs as f64);
        let filter = str_field(input, "filter");
        let summaries = crate::testrunner::run(
            &profile,
            &ctx.cwd,
            &ctx.cancel,
            Duration::from_secs_f64(timeout),
            filter.as_deref(),
        );
        if summaries.is_empty() {
            return ToolResult::err("test: no tests ran");
        }
        let mut out = String::new();
        let mut failed = false;
        for summary in &summaries {
            out.push_str(&format!("{}\n", summary.summary_line()));
            if !summary.ok {
                failed = true;
            }
            for failure in &summary.failures {
                out.push_str(&format!("  FAILED {failure}\n"));
            }
            if !summary.ok {
                out.push_str(&crate::util::truncate_str(&summary.output, 8000));
                out.push('\n');
            }
        }
        if failed {
            ToolResult::err(out)
        } else {
            ToolResult::ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_project_reports_a_clear_error() {
        let dir = std::env::temp_dir().join(format!("harmus-testtool-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = ToolCtx::new(dir.clone(), dir.clone());
        let r = TestTool.execute(&json!({}), &ctx);
        assert!(r.error);
        assert!(r.output.contains("no test command detected"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

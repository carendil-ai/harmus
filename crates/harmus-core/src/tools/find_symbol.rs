//! The find_symbol tool: locate symbol definitions and references.

use super::*;

pub struct FindSymbolTool;

impl Tool for FindSymbolTool {
    fn name(&self) -> &'static str {
        "find_symbol"
    }
    fn description(&self) -> &'static str {
        "Find where a symbol is defined and where it is used. Handles Rust, TypeScript/JavaScript, Python, Go, Java/Kotlin/C#, C/C++, Ruby, and PHP. Honours .harmusignore and .gitignore."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": prop("Exact symbol name, e.g. `apply_hunks` or `Session`"),
                "path": prop("Directory or file to search (defaults to the workspace root)"),
                "references": { "type": "boolean", "description": "Also list references (default false)" },
                "max_results": { "type": "number", "description": "Maximum hits (default 100, max 400)" }
            },
            "required": ["query"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(query) = str_field(input, "query") else {
            return ToolResult::err("find_symbol: missing required field `query`");
        };
        if query.trim().is_empty() {
            return ToolResult::err("find_symbol: query must not be empty");
        }
        let references = bool_field(input, "references");
        let max = input
            .get("max_results")
            .and_then(Value::as_u64)
            .map(|n| (n as usize).clamp(1, 400))
            .unwrap_or(100);

        let target = match str_field(input, "path") {
            Some(raw) => match ctx.resolve(&raw) {
                Ok(path) => path,
                Err(e) => return ToolResult::err(format!("find_symbol: {e}")),
            },
            None => ctx.root.clone(),
        };
        let (root, file_filter) = if target.is_file() {
            (
                target
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| ctx.root.clone()),
                Some(target),
            )
        } else {
            (target, None)
        };

        let mut hits = crate::symbols::search(&root, &query, references, max.saturating_mul(2));
        if let Some(file) = &file_filter {
            hits.retain(|h| root.join(&h.path) == *file);
        }
        hits.truncate(max);
        if hits.is_empty() {
            return ToolResult::ok(format!(
                "No {} for `{query}` under {}",
                if references {
                    "definitions or references"
                } else {
                    "definitions"
                },
                root.display()
            ));
        }
        let definitions = hits.iter().filter(|h| h.kind == "definition").count();
        let mut out = String::new();
        for hit in &hits {
            out.push_str(&format!(
                "{}:{}: {} — {}\n",
                hit.path, hit.line, hit.kind, hit.text
            ));
        }
        out.push_str(&format!(
            "{} hit(s): {definitions} definition(s), {} reference(s)",
            hits.len(),
            hits.len() - definitions
        ));
        ToolResult::ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_definitions_and_references() {
        let dir = std::env::temp_dir().join(format!("harmus-findsym-{}", crate::util::short_id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/a.ts"),
            "export function widget() {}\nwidget();\n",
        )
        .unwrap();
        let ctx = ToolCtx::new(dir.clone(), dir.clone());

        let defs = FindSymbolTool.execute(&json!({ "query": "widget" }), &ctx);
        assert!(!defs.error, "{}", defs.output);
        assert!(defs.output.contains("definition"));
        assert!(!defs
            .output
            .lines()
            .any(|line| line.contains(" — reference")));

        let all = FindSymbolTool.execute(&json!({ "query": "widget", "references": true }), &ctx);
        assert!(!all.error);
        assert!(all.output.contains("reference"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

//! The read tool: read file contents with line numbers, with head
//! truncation like the upstream coding-agent.

use super::*;
use std::io::Read;

pub struct ReadTool;

impl Tool for ReadTool {
    fn name(&self) -> &'static str {
        "read"
    }
    fn description(&self) -> &'static str {
        "Read file contents. Text is returned with line numbers (cat -n style). Use offset and limit for large files. Prefer this over cat or sed in bash."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": prop("Path to the file to read (relative to the cwd or absolute)"),
                "offset": { "type": "number", "description": "Line number to start reading from (1-indexed)" },
                "limit": { "type": "number", "description": "Maximum number of lines to read" }
            },
            "required": ["path"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(path) = str_field(input, "path") else {
            return ToolResult::err("read: missing required field `path`");
        };
        let path = resolve_path(&path, &ctx.cwd);
        if !path.exists() {
            return ToolResult::err(format!("read: no such file: {}", path.display()));
        }
        if path.is_dir() {
            return ToolResult::err(format!("read: {} is a directory (use ls)", path.display()));
        }

        let mut bytes = Vec::new();
        match std::fs::File::open(&path).and_then(|mut f| f.read_to_end(&mut bytes)) {
            Ok(_) => {}
            Err(e) => return ToolResult::err(format!("read: cannot read {}: {e}", path.display())),
        }

        // Binary detection: NUL byte in the first 8 KB.
        let probe = &bytes[..bytes.len().min(8192)];
        if probe.contains(&0u8) {
            return ToolResult::err(format!(
                "read: refusing to print binary file {} ({}); describe or parse it with bash instead",
                path.display(),
                crate::util::format_size(bytes.len() as u64)
            ));
        }

        let text = String::from_utf8_lossy(&bytes);
        let offset = input.get("offset").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .map(|l| (l as usize).clamp(1, DEFAULT_MAX_LINES))
            .unwrap_or(DEFAULT_MAX_LINES);

        let total_lines = text.lines().count();
        let start = (offset - 1).min(total_lines);
        let lines: Vec<&str> = text.lines().skip(start).take(limit).collect();
        let mut out = String::new();
        let mut nbytes = 0usize;
        let mut truncated = false;
        let mut shown = 0usize;
        for (i, line) in lines.iter().enumerate() {
            let lineno = start + i + 1;
            let entry = format!("{lineno:>6}\t{line}\n");
            if nbytes + entry.len() > DEFAULT_MAX_BYTES {
                truncated = true;
                break;
            }
            out.push_str(&entry);
            nbytes += entry.len();
            shown += 1;
        }

        let remaining_after = total_lines.saturating_sub(start + shown);
        if truncated || remaining_after > 0 {
            out.push_str(&format!(
                "… truncated: showing lines {}-{} of {}; use offset/limit to read more\n",
                start + 1,
                start + shown,
                total_lines
            ));
        }

        if out.is_empty() {
            out = "(empty file)\n".to_string();
        }
        out.push_str(&format!("({} total lines)", total_lines));
        ToolResult::ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn ctx() -> ToolCtx {
        let cwd = std::env::temp_dir();
        ToolCtx {
            cwd: cwd.clone(),
            root: cwd,
            cancel: Arc::new(AtomicBool::new(false)),
            env: vec![],
        }
    }

    #[test]
    fn reads_with_line_numbers() {
        let dir = std::env::temp_dir().join(format!("harmus-read-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.txt");
        std::fs::write(&f, "alpha\nbeta\n").unwrap();
        let mut c = ctx();
        c.cwd = dir.clone();
        let r = ReadTool.execute(&json!({ "path": "a.txt" }), &c);
        assert!(!r.error);
        assert!(r.output.contains("1\talpha"));
        assert!(r.output.contains("(2 total lines)"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_file_is_error_result() {
        let c = ctx();
        let r = ReadTool.execute(&json!({ "path": "definitely-missing-file" }), &c);
        assert!(r.error);
        assert!(r.output.contains("no such file"));
    }
}

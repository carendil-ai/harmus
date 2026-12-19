//! The read tool: file contents with line numbers, binary detection,
//! per-line truncation, and offset/limit paging.

use super::*;
use std::io::Read;

pub struct ReadTool;

/// Longest line rendered verbatim; minified files otherwise flood context.
const MAX_LINE_CHARS: usize = 2000;

impl Tool for ReadTool {
    fn name(&self) -> &'static str {
        "read"
    }
    fn description(&self) -> &'static str {
        "Read file contents. Text is returned with line numbers (cat -n style). Use offset and limit for large files. Refuses binary files. Prefer this over cat or sed in bash."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": prop("Path to the file to read (relative to the cwd or absolute inside the workspace)"),
                "offset": { "type": "number", "description": "Line number to start reading from (1-indexed)" },
                "limit": { "type": "number", "description": "Maximum number of lines to read" }
            },
            "required": ["path"]
        })
    }

    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult {
        let Some(raw_path) = str_field(input, "path") else {
            return ToolResult::err("read: missing required field `path`");
        };
        let path = match ctx.resolve(&raw_path) {
            Ok(path) => path,
            Err(e) => return ToolResult::err(format!("read: {e}")),
        };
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
        if crate::util::looks_binary(&bytes) {
            return ToolResult::err(format!(
                "read: refusing to print binary file {} ({}); describe or parse it with bash instead",
                path.display(),
                crate::util::format_size(bytes.len() as u64)
            ));
        }

        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        let offset = input
            .get("offset")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .max(1) as usize;
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .map(|l| (l as usize).clamp(1, DEFAULT_MAX_LINES))
            .unwrap_or(DEFAULT_MAX_LINES);

        let total_lines = text.lines().count();
        if offset > total_lines && total_lines > 0 {
            return ToolResult::err(format!(
                "read: offset {offset} is past the end of {} ({total_lines} lines)",
                path.display()
            ));
        }
        let start = (offset - 1).min(total_lines);
        let lines: Vec<&str> = text.lines().skip(start).take(limit).collect();
        let mut out = String::new();
        let mut nbytes = 0usize;
        let mut truncated = false;
        let mut shown = 0usize;
        for (i, line) in lines.iter().enumerate() {
            let lineno = start + i + 1;
            let rendered = if line.chars().count() > MAX_LINE_CHARS {
                let cut: String = line.chars().take(MAX_LINE_CHARS).collect();
                format!(
                    "{cut}… [line truncated, {} chars total]",
                    line.chars().count()
                )
            } else {
                (*line).to_string()
            };
            let entry = format!("{lineno:>6}\t{rendered}\n");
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
        out.push_str(&format!(
            "({} total lines, {})",
            total_lines,
            crate::util::format_size(bytes.len() as u64)
        ));
        ctx.mark_read(&path);
        ToolResult::ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (std::path::PathBuf, ToolCtx) {
        let dir = std::env::temp_dir().join(format!("harmus-read-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.clone(), ToolCtx::new(dir.clone(), dir))
    }

    #[test]
    fn reads_with_line_numbers() {
        let (dir, ctx) = setup();
        std::fs::write(dir.join("a.txt"), "alpha\nbeta\n").unwrap();
        let r = ReadTool.execute(&json!({ "path": "a.txt" }), &ctx);
        assert!(!r.error);
        assert!(r.output.contains("1\talpha"));
        assert!(r.output.contains("(2 total lines"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_file_is_error_result() {
        let (_dir, ctx) = setup();
        let r = ReadTool.execute(&json!({ "path": "definitely-missing-file" }), &ctx);
        assert!(r.error);
        assert!(r.output.contains("no such file"));
    }

    #[test]
    fn refuses_binary_files() {
        let (dir, ctx) = setup();
        std::fs::write(dir.join("bin"), [0u8, 1, 2, 3]).unwrap();
        let r = ReadTool.execute(&json!({ "path": "bin" }), &ctx);
        assert!(r.error);
        assert!(r.output.contains("binary"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn honors_offset_and_limit() {
        let (dir, ctx) = setup();
        std::fs::write(dir.join("a.txt"), "1\n2\n3\n4\n5\n").unwrap();
        let r = ReadTool.execute(&json!({ "path": "a.txt", "offset": 2, "limit": 2 }), &ctx);
        assert!(!r.error);
        assert!(r.output.contains("2\t2"));
        assert!(r.output.contains("3\t3"));
        assert!(!r.output.contains("4\t4"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn blocks_paths_outside_the_workspace() {
        let (dir, ctx) = setup();
        let r = ReadTool.execute(&json!({ "path": "../../etc/passwd" }), &ctx);
        assert!(r.error);
        assert!(r.output.contains("outside the workspace"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn truncates_very_long_lines() {
        let (dir, ctx) = setup();
        std::fs::write(dir.join("min.js"), "x".repeat(5000)).unwrap();
        let r = ReadTool.execute(&json!({ "path": "min.js" }), &ctx);
        assert!(!r.error);
        assert!(r.output.contains("line truncated"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

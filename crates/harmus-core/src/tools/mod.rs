//! Built-in tools: the coding-agent toolset (read, write, edit, bash, glob,
//! grep, ls), rebuilt in Rust.
//!
//! Tool results are plain text for the model; errors are reported as
//! `error: true` results so the model can recover.

use crate::types::ToolSpec;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Shared execution context passed to every tool call.
pub struct ToolCtx {
    /// Working directory of the session.
    pub cwd: PathBuf,
    /// Project root (where `.harmus`/`.harmusignore` live).
    pub root: PathBuf,
    /// Cancellation flag for the running turn.
    pub cancel: Arc<AtomicBool>,
    /// Values exposed to tools that want session identity (e.g. HARMUS_* env).
    pub env: Vec<(String, String)>,
}

/// Result of a tool execution.
pub struct ToolResult {
    /// Model-facing output text.
    pub output: String,
    /// Whether this was an error result.
    pub error: bool,
}

impl ToolResult {
    pub fn ok(output: impl Into<String>) -> Self {
        ToolResult { output: output.into(), error: false }
    }
    pub fn err(output: impl Into<String>) -> Self {
        ToolResult { output: output.into(), error: true }
    }
}

/// A built-in tool.
pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    /// JSON Schema for the input object.
    fn schema(&self) -> Value;
    fn execute(&self, input: &Value, ctx: &ToolCtx) -> ToolResult;

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().to_string(),
            description: self.description().to_string(),
            input_schema: self.schema(),
        }
    }
}

/// Default caps, mirroring the upstream coding-agent toolset.
pub const DEFAULT_MAX_LINES: usize = 2000;
pub const DEFAULT_MAX_BYTES: usize = 256 * 1024;

/// All built-in tools in registry order.
pub fn builtin_tools() -> Vec<Box<dyn Tool>> {
    vec![
        Box::new(read::ReadTool),
        Box::new(write::WriteTool),
        Box::new(edit::EditTool),
        Box::new(bash::BashTool),
        Box::new(glob::GlobTool),
        Box::new(grep::GrepTool),
        Box::new(ls::LsTool),
    ]
}

/// Resolve a tool input path (relative or absolute) against the cwd,
/// forbidding escapes above the filesystem root only when the input is
/// relative — absolute paths are honored as-is.
pub fn resolve_path(input: &str, cwd: &Path) -> PathBuf {
    let expanded = expand_home(input);
    let p = PathBuf::from(&expanded);
    if p.is_absolute() {
        p
    } else {
        cwd.join(p)
    }
}

/// `~` expansion for tool inputs.
pub fn expand_home(input: &str) -> String {
    if let Some(rest) = input.strip_prefix("~/").or_else(|| input.strip_prefix('~')) {
        let home = crate::util::home_dir();
        return home.join(rest).to_string_lossy().to_string();
    }
    input.to_string()
}

/// Read a string input field.
pub fn str_field(input: &Value, key: &str) -> Option<String> {
    input.get(key).and_then(Value::as_str).map(|s| s.to_string())
}

/// Small helper to make a JSON string schema property.
pub fn prop(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

/// Pretty one-line preview of a tool input for event display.
pub fn input_preview(name: &str, input: &Value) -> String {
    match name {
        "read" | "write" | "edit" => str_field(input, "path").unwrap_or_default(),
        "bash" => str_field(input, "command").unwrap_or_default(),
        "glob" => str_field(input, "pattern").unwrap_or_default(),
        "grep" => str_field(input, "pattern").unwrap_or_default(),
        "ls" => str_field(input, "path").unwrap_or_default(),
        _ => serde_json::to_string(input).unwrap_or_default(),
    }
}

pub mod bash;
pub mod edit;
pub mod glob;
pub mod grep;
pub mod ls;
pub mod read;
pub mod write;

//! Structured compiler and linter diagnostics for the detected project.

use crate::process::run_shell;
use crate::verify::{package_scripts, uses_bun, ProjectKind, ProjectProfile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// One diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub file: String,
    pub line: Option<u64>,
    pub column: Option<u64>,
    pub severity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub message: String,
}

/// The diagnostics run for a project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsReport {
    pub command: String,
    pub ok: bool,
    pub diagnostics: Vec<Diagnostic>,
    pub output: String,
}

const MAX_DIAGNOSTICS: usize = 200;

/// The command to run for structured diagnostics, when one is known.
pub fn command_for(profile: &ProjectProfile) -> Option<(String, Format)> {
    match profile.kind {
        ProjectKind::Rust => Some((
            "cargo check --all-targets --message-format=json".into(),
            Format::CargoJson,
        )),
        ProjectKind::Node => {
            let tsc = profile.root.join("node_modules/.bin/tsc");
            if tsc.is_file() {
                return Some((
                    "node_modules/.bin/tsc --noEmit --pretty false".into(),
                    Format::Tsc,
                ));
            }
            let scripts = package_scripts(&profile.root);
            if scripts.contains_key("typecheck") {
                let runner = if uses_bun(&profile.root) {
                    "bun run"
                } else {
                    "npm run --silent"
                };
                return Some((format!("{runner} typecheck"), Format::Generic));
            }
            None
        }
        ProjectKind::Python => {
            if crate::verify::command_exists("ruff") {
                Some(("ruff check --output-format=concise .".into(), Format::Ruff))
            } else {
                None
            }
        }
        ProjectKind::Go => Some(("go vet ./...".into(), Format::Generic)),
        ProjectKind::Unknown => None,
    }
}

/// Output format of the diagnostics command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    CargoJson,
    Tsc,
    Ruff,
    Generic,
}

/// Run the diagnostics command and parse its output.
pub fn run(
    profile: &ProjectProfile,
    cwd: &Path,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<DiagnosticsReport, String> {
    let (command, format) = command_for(profile).ok_or_else(|| {
        format!(
            "diagnostics: no compiler or linter detected for this {} project; configure verify.commands or run the project's own check",
            profile.kind.as_str()
        )
    })?;
    let outcome = run_shell(&command, cwd, Some(timeout), cancel, &[], 512 * 1024)
        .map_err(|e| format!("diagnostics: {e}"))?;
    let mut diagnostics = parse(&outcome.output, format);
    if diagnostics.is_empty() && !outcome.success() {
        diagnostics.push(Diagnostic {
            file: String::new(),
            line: None,
            column: None,
            severity: "error".into(),
            code: None,
            message: crate::util::truncate_str(outcome.output.trim(), 4000),
        });
    }
    Ok(DiagnosticsReport {
        command,
        ok: outcome.success(),
        diagnostics,
        output: crate::util::truncate_str(&outcome.output, 20 * 1024),
    })
}

/// Parse tool output into deduplicated diagnostics.
pub fn parse(output: &str, format: Format) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parsed: Vec<Diagnostic> = match format {
            Format::CargoJson => parse_cargo_json(line),
            Format::Tsc => parse_tsc(line).into_iter().collect(),
            Format::Ruff => parse_ruff(line).into_iter().collect(),
            Format::Generic => parse_generic(line).into_iter().collect(),
        };
        for diagnostic in parsed {
            let key = (
                diagnostic.file.clone(),
                diagnostic.line,
                diagnostic.column,
                diagnostic.code.clone(),
                diagnostic.message.clone(),
            );
            if seen.insert(key) {
                out.push(diagnostic);
            }
            if out.len() >= MAX_DIAGNOSTICS {
                return out;
            }
        }
    }
    out
}

fn parse_cargo_json(line: &str) -> Vec<Diagnostic> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
        return Vec::new();
    };
    if value.get("reason").and_then(|r| r.as_str()) != Some("compiler-message") {
        return Vec::new();
    }
    let Some(message) = value.get("message") else {
        return Vec::new();
    };
    let level = message
        .get("level")
        .and_then(|l| l.as_str())
        .unwrap_or("error");
    if !matches!(level, "error" | "warning" | "note" | "help") {
        return Vec::new();
    }
    let text = message
        .get("message")
        .and_then(|m| m.as_str())
        .unwrap_or_default()
        .to_string();
    let code = message
        .pointer("/code/code")
        .and_then(|c| c.as_str())
        .map(str::to_string);
    let spans = message.get("spans").and_then(|s| s.as_array());
    let mut out = Vec::new();
    if let Some(spans) = spans {
        let primary = spans
            .iter()
            .find(|s| {
                s.get("is_primary")
                    .and_then(|p| p.as_bool())
                    .unwrap_or(false)
            })
            .or_else(|| spans.first());
        if let Some(span) = primary {
            out.push(Diagnostic {
                file: span
                    .get("file_name")
                    .and_then(|f| f.as_str())
                    .unwrap_or_default()
                    .to_string(),
                line: span.get("line_start").and_then(|l| l.as_u64()),
                column: span.get("column_start").and_then(|c| c.as_u64()),
                severity: normalize_severity(level),
                code,
                message: text,
            });
            return out;
        }
    }
    out.push(Diagnostic {
        file: String::new(),
        line: None,
        column: None,
        severity: normalize_severity(level),
        code,
        message: text,
    });
    out
}

fn parse_tsc(line: &str) -> Option<Diagnostic> {
    // src/a.ts(3,5): error TS2322: message
    let (file, rest) = line.split_once('(')?;
    let (position, rest) = rest.split_once("): ")?;
    let (line_no, col) = position.split_once(',')?;
    let (severity, message) = rest.split_once(": ")?;
    let (severity, code) = match severity.split_once(' ') {
        Some((sev, code)) => (sev, Some(code.to_string())),
        None => (severity, None),
    };
    if !matches!(severity, "error" | "warning" | "info") {
        return None;
    }
    Some(Diagnostic {
        file: file.to_string(),
        line: line_no.parse().ok(),
        column: col.parse().ok(),
        severity: severity.to_string(),
        code,
        message: message.to_string(),
    })
}

fn parse_ruff(line: &str) -> Option<Diagnostic> {
    // path:line:col: CODE message
    let mut parts = line.splitn(4, ':');
    let file = parts.next()?.to_string();
    let line_no = parts.next()?.trim().parse().ok();
    let col = parts.next()?.trim().parse().ok();
    let rest = parts.next()?.trim();
    if file.is_empty() || line_no.is_none() {
        return None;
    }
    let (code, message) = match rest.split_once(' ') {
        Some((code, message))
            if code
                .chars()
                .next()
                .map(|c| c.is_ascii_uppercase())
                .unwrap_or(false) =>
        {
            (
                Some(code.to_string()),
                message.trim_start_matches("[*] ").to_string(),
            )
        }
        _ => (None, rest.to_string()),
    };
    Some(Diagnostic {
        file,
        line: line_no,
        column: col,
        severity: "warning".into(),
        code,
        message,
    })
}

fn parse_generic(line: &str) -> Option<Diagnostic> {
    // path:line:col: message (go vet, tsc --pretty false fallbacks)
    let mut parts = line.splitn(4, ':');
    let file = parts.next()?.to_string();
    let line_no: u64 = parts.next()?.trim().parse().ok()?;
    let col: u64 = parts.next()?.trim().parse().ok()?;
    let message = parts.next()?.trim().to_string();
    if file.is_empty() || message.is_empty() {
        return None;
    }
    let lower = message.to_lowercase();
    let severity =
        if lower.contains("error") || lower.contains("undefined") || lower.contains("cannot") {
            "error"
        } else if lower.contains("warning") {
            "warning"
        } else {
            "info"
        };
    Some(Diagnostic {
        file,
        line: Some(line_no),
        column: Some(col),
        severity: severity.into(),
        code: None,
        message,
    })
}

fn normalize_severity(level: &str) -> String {
    match level {
        "warning" => "warning".into(),
        "note" | "help" => "info".into(),
        _ => "error".into(),
    }
}

/// Render diagnostics for the model and the user.
pub fn render(report: &DiagnosticsReport) -> String {
    if report.diagnostics.is_empty() {
        return if report.ok {
            format!("No diagnostics from `{}`", report.command)
        } else {
            format!(
                "`{}` failed with no parseable diagnostics:\n{}",
                report.command, report.output
            )
        };
    }
    let errors = report
        .diagnostics
        .iter()
        .filter(|d| d.severity == "error")
        .count();
    let warnings = report
        .diagnostics
        .iter()
        .filter(|d| d.severity == "warning")
        .count();
    let mut out = format!(
        "{} diagnostic(s) from `{}`: {errors} error(s), {warnings} warning(s)\n",
        report.diagnostics.len(),
        report.command
    );
    for diagnostic in &report.diagnostics {
        let location = match (diagnostic.line, diagnostic.column) {
            (Some(line), Some(col)) => format!("{}:{line}:{col}", diagnostic.file),
            (Some(line), None) => format!("{}:{line}", diagnostic.file),
            _ => diagnostic.file.clone(),
        };
        let code = diagnostic
            .code
            .as_deref()
            .map(|c| format!(" [{c}]"))
            .unwrap_or_default();
        out.push_str(&format!(
            "{location}: {}{code}: {}\n",
            diagnostic.severity, diagnostic.message
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cargo_compiler_messages() {
        let line = r#"{"reason":"compiler-message","message":{"message":"mismatched types","level":"error","code":{"code":"E0308"},"spans":[{"file_name":"src/main.rs","line_start":7,"column_start":9,"is_primary":true}]}}"#;
        let parsed = parse_cargo_json(line);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].file, "src/main.rs");
        assert_eq!(parsed[0].line, Some(7));
        assert_eq!(parsed[0].severity, "error");
        assert_eq!(parsed[0].code.as_deref(), Some("E0308"));
    }

    #[test]
    fn parses_tsc_and_ruff() {
        let tsc =
            parse_tsc("src/a.ts(3,5): error TS2322: Type 'string' is not assignable").unwrap();
        assert_eq!(tsc.file, "src/a.ts");
        assert_eq!(tsc.line, Some(3));
        assert_eq!(tsc.code.as_deref(), Some("TS2322"));

        let ruff = parse_ruff("src/a.py:1:8: F401 [*] unused import").unwrap();
        assert_eq!(ruff.code.as_deref(), Some("F401"));
        assert_eq!(ruff.line, Some(1));
        assert_eq!(ruff.message, "unused import");
    }

    #[test]
    fn deduplicates_and_renders() {
        let output = "src/a.ts(1,1): error TS1: bad\nsrc/a.ts(1,1): error TS1: bad\n";
        let parsed = parse(output, Format::Tsc);
        assert_eq!(parsed.len(), 1);
        let report = DiagnosticsReport {
            command: "tsc".into(),
            ok: false,
            diagnostics: parsed,
            output: output.into(),
        };
        let rendered = render(&report);
        assert!(rendered.contains("1 diagnostic(s)"));
        assert!(rendered.contains("src/a.ts:1:1"));
    }

    #[test]
    fn unknown_projects_have_no_command() {
        let profile = ProjectProfile {
            kind: ProjectKind::Unknown,
            root: std::path::PathBuf::from("."),
            verify_commands: vec![],
            test_commands: vec![],
        };
        assert!(command_for(&profile).is_none());
    }
}

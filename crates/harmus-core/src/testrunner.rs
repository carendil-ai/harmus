//! Structured test execution: run the project's test command and parse
//! pass/fail counts and failure names.

use crate::process::run_shell;
use crate::verify::{ProjectKind, ProjectProfile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Result of one test command.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestSummary {
    pub command: String,
    pub ok: bool,
    pub passed: u64,
    pub failed: u64,
    pub ignored: u64,
    pub failures: Vec<String>,
    pub exit: Option<i32>,
    pub duration_ms: u64,
    pub timed_out: bool,
    pub output: String,
}

impl TestSummary {
    pub fn summary_line(&self) -> String {
        if self.timed_out {
            return format!("tests: TIMED OUT — `{}`", self.command);
        }
        let mut out = format!("{} passed, {} failed", self.passed, self.failed);
        if self.ignored > 0 {
            out.push_str(&format!(", {} ignored", self.ignored));
        }
        format!("tests: {out} — `{}`", self.command)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedCounts {
    pub passed: u64,
    pub failed: u64,
    pub ignored: u64,
    pub failures: Vec<String>,
}

/// Append a filter to a test command for the project kind.
pub fn with_filter(command: &str, kind: ProjectKind, filter: Option<&str>) -> String {
    let Some(filter) = filter.map(str::trim).filter(|f| !f.is_empty()) else {
        return command.to_string();
    };
    match kind {
        ProjectKind::Rust => {
            if command.starts_with("cargo test") {
                command.replacen("cargo test", &format!("cargo test {filter}"), 1)
            } else {
                format!("{command} {filter}")
            }
        }
        ProjectKind::Node => {
            if command.starts_with("bun test") {
                format!("{command} -t {filter}")
            } else {
                format!("{command} {filter}")
            }
        }
        ProjectKind::Python => format!("{command} -k {filter}"),
        ProjectKind::Go => {
            if command.starts_with("go test") {
                format!("{command} -run {filter}")
            } else {
                format!("{command} {filter}")
            }
        }
        ProjectKind::Unknown => command.to_string(),
    }
}

/// Run the project's test commands.
pub fn run(
    profile: &ProjectProfile,
    cwd: &Path,
    cancel: &AtomicBool,
    timeout: Duration,
    filter: Option<&str>,
) -> Vec<TestSummary> {
    let mut out = Vec::new();
    for command in &profile.test_commands {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let command = with_filter(command, profile.kind, filter);
        match run_shell(&command, cwd, Some(timeout), cancel, &[], 64 * 1024) {
            Ok(outcome) => {
                let parsed = parse_output(&outcome.output, profile.kind);
                let failed = if parsed.failed == 0 && !outcome.success() && !outcome.timed_out {
                    1
                } else {
                    parsed.failed
                };
                let mut failures = parsed.failures;
                if failures.is_empty() && failed > 0 && !outcome.timed_out {
                    failures.push(crate::util::truncate_str(outcome.output.trim(), 1000));
                }
                out.push(TestSummary {
                    command,
                    ok: outcome.success() && failed == 0,
                    passed: parsed.passed,
                    failed,
                    ignored: parsed.ignored,
                    failures: failures.into_iter().take(50).collect(),
                    exit: outcome.exit,
                    duration_ms: outcome.duration_ms,
                    timed_out: outcome.timed_out,
                    output: crate::util::truncate_str(&outcome.output, 20 * 1024),
                });
                if outcome.timed_out || outcome.cancelled {
                    break;
                }
            }
            Err(e) => {
                out.push(TestSummary {
                    command,
                    ok: false,
                    passed: 0,
                    failed: 1,
                    ignored: 0,
                    failures: vec![e],
                    exit: None,
                    duration_ms: 0,
                    timed_out: false,
                    output: String::new(),
                });
                break;
            }
        }
    }
    out
}

/// Parse test output for the project kind.
pub fn parse_output(output: &str, kind: ProjectKind) -> ParsedCounts {
    match kind {
        ProjectKind::Rust => parse_cargo(output),
        ProjectKind::Node => parse_bun(output),
        ProjectKind::Python => parse_pytest(output),
        ProjectKind::Go => parse_go(output),
        ProjectKind::Unknown => parse_generic(output),
    }
}

pub fn parse_cargo(output: &str) -> ParsedCounts {
    let mut counts = ParsedCounts::default();
    let mut in_failures = false;
    let mut failures = BTreeSet::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("test result: ") {
            // ok. 12 passed; 0 failed; 0 ignored; ...
            for part in rest.split(';') {
                let part = part.trim();
                if part.ends_with(" passed") {
                    counts.passed += count_before(part, "passed");
                } else if part.ends_with(" failed") {
                    counts.failed += count_before(part, "failed");
                } else if part.ends_with(" ignored") {
                    counts.ignored += count_before(part, "ignored");
                }
            }
            in_failures = false;
            continue;
        }
        if trimmed == "failures:" {
            in_failures = true;
            continue;
        }
        if in_failures {
            if trimmed.is_empty() || trimmed.starts_with("test result:") {
                in_failures = false;
                continue;
            }
            if !trimmed.contains("stdout ----") && !trimmed.starts_with("---- ") {
                failures.insert(trimmed.to_string());
            }
        }
    }
    counts.failures = failures.into_iter().collect();
    counts
}

fn count_before(part: &str, word: &str) -> u64 {
    part.strip_suffix(word)
        .and_then(|prefix| prefix.split_whitespace().last())
        .and_then(|n| n.trim_end_matches('.').parse().ok())
        .unwrap_or(0)
}

pub fn parse_bun(output: &str) -> ParsedCounts {
    let mut counts = ParsedCounts::default();
    let mut failures = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("(pass) ") {
            counts.passed += 1;
            let _ = rest;
        } else if let Some(rest) = trimmed.strip_prefix("(fail) ") {
            counts.failed += 1;
            failures.push(rest.split(" [").next().unwrap_or(rest).trim().to_string());
        } else if let Some(rest) = trimmed
            .strip_prefix("(skip) ")
            .or_else(|| trimmed.strip_prefix("(todo) "))
        {
            counts.ignored += 1;
            let _ = rest;
        } else if let Some(rest) = trimmed.strip_prefix("Ran ") {
            // Ran 13 tests across 1 file.
            if counts.passed == 0 && counts.failed == 0 {
                let _ = rest;
            }
        } else if let Some(rest) = trimmed
            .strip_suffix(" pass")
            .or_else(|| trimmed.strip_suffix(" pass."))
        {
            if let Ok(n) = rest.trim().parse() {
                counts.passed = counts.passed.max(n);
            }
        } else if let Some(rest) = trimmed
            .strip_suffix(" fail")
            .or_else(|| trimmed.strip_suffix(" fail."))
        {
            if let Ok(n) = rest.trim().parse() {
                counts.failed = counts.failed.max(n);
            }
        }
    }
    counts.failures = failures;
    counts
}

pub fn parse_pytest(output: &str) -> ParsedCounts {
    let mut counts = ParsedCounts::default();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("FAILED ") {
            counts.failed += 1;
            counts
                .failures
                .push(rest.split(" - ").next().unwrap_or(rest).to_string());
            continue;
        }
        if trimmed.contains(" passed") || trimmed.contains(" failed") || trimmed.contains(" error")
        {
            // 1 passed, 2 failed in 0.12s
            for part in trimmed.split(',') {
                let part = part.trim();
                let number = part
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok());
                let Some(number) = number else { continue };
                if part.contains("passed") {
                    counts.passed = counts.passed.max(number);
                } else if part.contains("failed") || part.contains("error") {
                    counts.failed = counts.failed.max(number);
                } else if part.contains("skipped") || part.contains("xfailed") {
                    counts.ignored = counts.ignored.max(number);
                }
            }
        }
    }
    counts
}

pub fn parse_go(output: &str) -> ParsedCounts {
    let mut counts = ParsedCounts::default();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("--- FAIL: ") {
            counts.failed += 1;
            counts
                .failures
                .push(rest.split(' ').next().unwrap_or(rest).to_string());
        } else if trimmed.starts_with("FAIL") && !trimmed.starts_with("FAIL\t") {
            // A package-level failure without an individual test name.
            if counts.failed == 0 {
                counts.failed = 1;
            }
        } else if trimmed.starts_with("ok ") {
            counts.passed += 1;
        }
    }
    counts
}

fn parse_generic(output: &str) -> ParsedCounts {
    let mut counts = ParsedCounts::default();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("FAILED ") || trimmed.contains(" FAILED") {
            counts.failed += 1;
            counts.failures.push(trimmed.chars().take(200).collect());
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cargo_output() {
        let output = "\nrunning 3 tests\ntest a ... ok\ntest b ... FAILED\n\nfailures:\n\n---- b stdout ----\nthread panicked\n\nfailures:\n    b\n\ntest result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n";
        let parsed = parse_cargo(output);
        assert_eq!(parsed.passed, 2);
        assert_eq!(parsed.failed, 1);
        assert_eq!(parsed.failures, vec!["b".to_string()]);
    }

    #[test]
    fn parses_bun_output() {
        let output = "(pass) math > adds [0.10ms]\n(pass) math > subtracts [0.05ms]\n(fail) math > divides [0.20ms]\n\n 2 pass\n 1 fail\nRan 3 tests across 1 file.\n";
        let parsed = parse_bun(output);
        assert_eq!((parsed.passed, parsed.failed), (2, 1));
        assert_eq!(parsed.failures, vec!["math > divides".to_string()]);
    }

    #[test]
    fn parses_pytest_and_go() {
        let pytest = "FAILED tests/test_a.py::test_one - assert 1 == 2\n1 failed, 2 passed, 1 skipped in 0.2s\n";
        let parsed = parse_pytest(pytest);
        assert_eq!((parsed.passed, parsed.failed, parsed.ignored), (2, 1, 1));

        let go =
            "--- FAIL: TestThing (0.00s)\nFAIL\texample/pkg\t0.01s\nok  \texample/other\t0.02s\n";
        let parsed = parse_go(go);
        assert_eq!((parsed.passed, parsed.failed), (1, 1));
        assert_eq!(parsed.failures, vec!["TestThing".to_string()]);
    }

    #[test]
    fn adds_filters_per_project() {
        assert_eq!(
            with_filter("cargo test --quiet", ProjectKind::Rust, Some("foo")),
            "cargo test foo --quiet"
        );
        assert_eq!(
            with_filter("bun test", ProjectKind::Node, Some("foo")),
            "bun test -t foo"
        );
        assert_eq!(
            with_filter("pytest -q", ProjectKind::Python, Some("foo")),
            "pytest -q -k foo"
        );
        assert_eq!(
            with_filter("go test ./...", ProjectKind::Go, Some("Foo")),
            "go test ./... -run Foo"
        );
        assert_eq!(
            with_filter("cargo test", ProjectKind::Rust, None),
            "cargo test"
        );
    }
}

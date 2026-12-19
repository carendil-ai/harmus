//! Pure rendering logic for the TUI: markdown, syntax highlighting, tool
//! output collapsing, input history, and the status line. Kept free of
//! OpenTUI types so it can be unit-tested.

/// A style category mapped to a theme color by the TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleKey {
    Text,
    Muted,
    Accent,
    Success,
    Code,
    CodeBlock,
    Bold,
    Italic,
}

/// A styled run of text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: StyleKey,
}

impl Span {
    pub fn new(text: impl Into<String>, style: StyleKey) -> Span {
        Span {
            text: text.into(),
            style,
        }
    }
}

/// One rendered line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StyledLine {
    pub spans: Vec<Span>,
}

impl StyledLine {
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }

    fn push(&mut self, text: impl Into<String>, style: StyleKey) {
        let text = text.into();
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.spans.last_mut() {
            if last.style == style {
                last.text.push_str(&text);
                return;
            }
        }
        self.spans.push(Span::new(text, style));
    }
}

/// Render assistant markdown into styled lines.
pub fn render_markdown(text: &str) -> Vec<StyledLine> {
    let mut out = Vec::new();
    let mut in_code = false;
    let mut lang = String::new();
    for raw in text.split('\n') {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                in_code = false;
                let mut closing = StyledLine::default();
                closing.push("└", StyleKey::Muted);
                out.push(closing);
            } else {
                in_code = true;
                lang = trimmed.trim_start_matches("```").trim().to_lowercase();
                let mut opening = StyledLine::default();
                opening.push("┌ ", StyleKey::Muted);
                opening.push(
                    if lang.is_empty() {
                        "code".to_string()
                    } else {
                        lang.clone()
                    },
                    StyleKey::Muted,
                );
                out.push(opening);
            }
            continue;
        }
        if in_code {
            let mut styled = StyledLine::default();
            styled.push("│ ", StyleKey::Muted);
            for span in highlight_code(line, &lang) {
                styled.push(span.text, span.style);
            }
            out.push(styled);
            continue;
        }
        if trimmed.is_empty() {
            out.push(StyledLine::default());
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            let mut styled = StyledLine::default();
            styled.push("─".repeat(40), StyleKey::Muted);
            out.push(styled);
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
        {
            let mut styled = StyledLine::default();
            styled.push("▸ ", StyleKey::Accent);
            styled.push(rest, StyleKey::Bold);
            out.push(styled);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            let mut styled = StyledLine::default();
            styled.push("■ ", StyleKey::Accent);
            styled.push(rest, StyleKey::Bold);
            out.push(styled);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("> ") {
            let mut styled = StyledLine::default();
            styled.push("│ ", StyleKey::Muted);
            for span in inline(rest, StyleKey::Muted) {
                styled.push(span.text, span.style);
            }
            out.push(styled);
            continue;
        }
        if let Some(rest) = bullet_content(trimmed) {
            let mut styled = StyledLine::default();
            styled.push("• ", StyleKey::Accent);
            for span in inline(rest, StyleKey::Text) {
                styled.push(span.text, span.style);
            }
            out.push(styled);
            continue;
        }
        if let Some((marker, rest)) = numbered_item(trimmed) {
            let mut styled = StyledLine::default();
            styled.push(format!("{marker} "), StyleKey::Accent);
            for span in inline(rest, StyleKey::Text) {
                styled.push(span.text, span.style);
            }
            out.push(styled);
            continue;
        }
        let mut styled = StyledLine::default();
        for span in inline(trimmed, StyleKey::Text) {
            styled.push(span.text, span.style);
        }
        out.push(styled);
    }
    if out.is_empty() {
        out.push(StyledLine::default());
    }
    out
}

fn bullet_content(line: &str) -> Option<&str> {
    for prefix in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return Some(rest);
        }
    }
    None
}

fn numbered_item(line: &str) -> Option<(String, &str)> {
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let rest = &line[digits..];
    if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
        return Some((format!("{}.", &line[..digits]), rest));
    }
    None
}

/// Parse inline markdown: code spans, bold, italic, and links.
fn inline(text: &str, base: StyleKey) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans = Vec::new();
    let mut buffer = String::new();
    let mut i = 0;
    let flush = |buffer: &mut String, spans: &mut Vec<Span>| {
        if !buffer.is_empty() {
            spans.push(Span::new(std::mem::take(buffer), base));
        }
    };
    while i < chars.len() {
        if chars[i] == '`' {
            if let Some(end) = find_char(&chars, i + 1, '`') {
                flush(&mut buffer, &mut spans);
                spans.push(Span::new(
                    chars[i + 1..end].iter().collect::<String>(),
                    StyleKey::Code,
                ));
                i = end + 1;
                continue;
            }
        }
        if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '*' {
            if let Some(end) = find_pair(&chars, i + 2, '*', '*') {
                flush(&mut buffer, &mut spans);
                spans.push(Span::new(
                    chars[i + 2..end].iter().collect::<String>(),
                    StyleKey::Bold,
                ));
                i = end + 2;
                continue;
            }
        }
        if (chars[i] == '*' || chars[i] == '_') && i + 1 < chars.len() {
            let marker = chars[i];
            if let Some(end) = find_char(&chars, i + 1, marker) {
                if end > i + 1 {
                    flush(&mut buffer, &mut spans);
                    spans.push(Span::new(
                        chars[i + 1..end].iter().collect::<String>(),
                        StyleKey::Italic,
                    ));
                    i = end + 1;
                    continue;
                }
            }
        }
        if chars[i] == '[' {
            if let Some(close) = find_char(&chars, i + 1, ']') {
                if close + 1 < chars.len() && chars[close + 1] == '(' {
                    if let Some(end) = find_char(&chars, close + 2, ')') {
                        flush(&mut buffer, &mut spans);
                        spans.push(Span::new(
                            chars[i + 1..close].iter().collect::<String>(),
                            StyleKey::Accent,
                        ));
                        spans.push(Span::new(" (", StyleKey::Muted));
                        spans.push(Span::new(
                            chars[close + 2..end].iter().collect::<String>(),
                            StyleKey::Muted,
                        ));
                        spans.push(Span::new(")", StyleKey::Muted));
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        buffer.push(chars[i]);
        i += 1;
    }
    flush(&mut buffer, &mut spans);
    if spans.is_empty() {
        spans.push(Span::new(String::new(), base));
    }
    spans
}

fn find_char(chars: &[char], start: usize, target: char) -> Option<usize> {
    (start..chars.len()).find(|i| chars[*i] == target)
}

fn find_pair(chars: &[char], start: usize, first: char, second: char) -> Option<usize> {
    let mut i = start;
    while i + 1 < chars.len() {
        if chars[i] == first && chars[i + 1] == second {
            return Some(i);
        }
        i += 1;
    }
    None
}

const KEYWORDS: &[&str] = &[
    "fn",
    "let",
    "mut",
    "pub",
    "use",
    "mod",
    "struct",
    "enum",
    "impl",
    "trait",
    "match",
    "if",
    "else",
    "for",
    "while",
    "loop",
    "return",
    "async",
    "await",
    "const",
    "static",
    "type",
    "where",
    "self",
    "function",
    "class",
    "interface",
    "export",
    "import",
    "from",
    "default",
    "extends",
    "new",
    "this",
    "var",
    "def",
    "lambda",
    "pass",
    "raise",
    "try",
    "except",
    "with",
    "as",
    "in",
    "not",
    "and",
    "or",
    "func",
    "package",
    "range",
    "defer",
    "go",
    "chan",
    "select",
    "map",
    "switch",
    "case",
    "break",
    "continue",
    "true",
    "false",
    "null",
    "nil",
    "None",
    "True",
    "False",
    "void",
    "int",
    "string",
    "bool",
];

/// Lightweight syntax highlighting for fenced code.
pub fn highlight_code(line: &str, lang: &str) -> Vec<Span> {
    if lang.is_empty() {
        return vec![Span::new(line, StyleKey::CodeBlock)];
    }
    let comment = match lang {
        "python" | "py" | "sh" | "bash" | "yaml" | "yml" | "toml" | "rb" => "#",
        "sql" | "lua" => "--",
        _ => "//",
    };
    let chars: Vec<char> = line.chars().collect();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            let start = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            spans.push(Span::new(
                chars[start..i].iter().collect::<String>(),
                StyleKey::CodeBlock,
            ));
            continue;
        }
        let suffix: String = chars[i..].iter().collect();
        if suffix.starts_with(comment) {
            spans.push(Span::new(suffix, StyleKey::Muted));
            break;
        }
        if c == '"' || c == '\'' || c == '`' {
            let quote = c;
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            spans.push(Span::new(
                chars[start..i.min(chars.len())].iter().collect::<String>(),
                StyleKey::Success,
            ));
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            spans.push(Span::new(
                chars[start..i].iter().collect::<String>(),
                StyleKey::Code,
            ));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let style = if KEYWORDS.contains(&word.as_str()) {
                StyleKey::Accent
            } else {
                StyleKey::CodeBlock
            };
            spans.push(Span::new(word, style));
            continue;
        }
        spans.push(Span::new(c.to_string(), StyleKey::CodeBlock));
        i += 1;
    }
    spans
}

/// Collapse or expand a tool output for display.
pub fn tool_output_lines(output: &str, expanded: bool, collapsed_lines: usize) -> Vec<String> {
    let lines: Vec<&str> = output.trim_end().split('\n').collect();
    if output.trim().is_empty() {
        return vec!["(no output)".to_string()];
    }
    if expanded {
        return lines.into_iter().map(str::to_string).collect();
    }
    let shown = collapsed_lines.max(1);
    if lines.len() <= shown {
        return lines.into_iter().map(str::to_string).collect();
    }
    let mut out: Vec<String> = lines[..shown].iter().map(|s| s.to_string()).collect();
    out.push(format!(
        "… {} more line(s) (Ctrl+O to expand)",
        lines.len() - shown
    ));
    out
}

/// Input history with a draft slot.
#[derive(Debug, Default)]
pub struct History {
    entries: Vec<String>,
    index: Option<usize>,
    draft: String,
}

impl History {
    pub fn push(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        if self.entries.last().map(|e| e == line).unwrap_or(false) {
            self.index = None;
            return;
        }
        self.entries.push(line.to_string());
        self.index = None;
    }

    pub fn previous(&mut self, current: &str) -> Option<String> {
        if self.entries.is_empty() {
            return None;
        }
        let index = match self.index {
            Some(0) => 0,
            Some(i) => i - 1,
            None => {
                self.draft = current.to_string();
                self.entries.len() - 1
            }
        };
        self.index = Some(index);
        self.entries.get(index).cloned()
    }

    pub fn next(&mut self) -> Option<String> {
        let index = self.index?;
        if index + 1 >= self.entries.len() {
            self.index = None;
            return Some(std::mem::take(&mut self.draft));
        }
        self.index = Some(index + 1);
        self.entries.get(index + 1).cloned()
    }

    pub fn reset(&mut self) {
        self.index = None;
        self.draft.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Inputs for the status line.
pub struct StatusInfo<'a> {
    pub model: &'a str,
    pub provider_kind: &'a str,
    pub context_percent: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub running: bool,
    pub spinner: &'a str,
    pub plan: Option<&'a str>,
    pub session: Option<&'a str>,
}

/// Compose the status line.
pub fn status_line(info: &StatusInfo<'_>) -> String {
    let state = if info.running {
        format!("{} working", info.spinner)
    } else {
        "ready".to_string()
    };
    let mut line = format!(
        "{} · {} · ctx {:.0}% · {} in / {} out",
        info.model, info.provider_kind, info.context_percent, info.input_tokens, info.output_tokens
    );
    if let Some(plan) = info.plan {
        line.push_str(&format!(" · plan {plan}"));
    }
    line.push_str(&format!(" · {state}"));
    if let Some(session) = info.session {
        line.push_str(&format!(" · {session}"));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_headings_bullets_and_code() {
        let text = "# Title\n\nSome **bold** and `code`.\n- item one\n1. first\n```rust\nfn main() { let x = \"hi\"; } // c\n```\n";
        let lines = render_markdown(text);
        let flat: Vec<String> = lines.iter().map(|l| l.text()).collect();
        assert!(flat.iter().any(|l| l.contains("Title")));
        assert!(flat.iter().any(|l| l.contains("• item one")));
        assert!(flat.iter().any(|l| l.contains("1. first")));
        let code = lines.iter().find(|l| l.text().contains("fn main")).unwrap();
        assert!(code
            .spans
            .iter()
            .any(|s| s.text == "fn" && s.style == StyleKey::Accent));
        assert!(code
            .spans
            .iter()
            .any(|s| s.text.contains("\"hi\"") && s.style == StyleKey::Success));
        assert!(code
            .spans
            .iter()
            .any(|s| s.style == StyleKey::Muted && s.text.contains("// c")));
        let bold = lines.iter().find(|l| l.text().contains("bold")).unwrap();
        assert!(bold
            .spans
            .iter()
            .any(|s| s.style == StyleKey::Bold && s.text == "bold"));
    }

    #[test]
    fn renders_links_and_blockquotes() {
        let lines = render_markdown("> quoted\nSee [docs](https://example.com).");
        assert_eq!(lines[0].text(), "│ quoted");
        assert!(lines[1].text().contains("docs (https://example.com)"));
    }

    #[test]
    fn collapses_tool_output() {
        let output = "1\n2\n3\n4\n5";
        let collapsed = tool_output_lines(output, false, 3);
        assert_eq!(collapsed.len(), 4);
        assert!(collapsed[3].contains("2 more"));
        let expanded = tool_output_lines(output, true, 3);
        assert_eq!(expanded.len(), 5);
        assert_eq!(
            tool_output_lines("", false, 3),
            vec!["(no output)".to_string()]
        );
    }

    #[test]
    fn history_navigates_and_restores_draft() {
        let mut history = History::default();
        history.push("one");
        history.push("two");
        assert_eq!(history.previous("draft").as_deref(), Some("two"));
        assert_eq!(history.previous("draft").as_deref(), Some("one"));
        assert_eq!(history.previous("draft").as_deref(), Some("one"));
        assert_eq!(history.next().as_deref(), Some("two"));
        assert_eq!(history.next().as_deref(), Some("draft"));
        assert_eq!(history.next(), None);
    }

    #[test]
    fn history_ignores_duplicates() {
        let mut history = History::default();
        history.push("same");
        history.push("same");
        assert_eq!(history.len(), 1);
        assert!(History::default().previous("x").is_none());
    }

    #[test]
    fn status_line_reports_usage_and_state() {
        let line = status_line(&StatusInfo {
            model: "anthropic/claude",
            provider_kind: "api",
            context_percent: 42.4,
            input_tokens: 1200,
            output_tokens: 340,
            running: true,
            spinner: "⠋",
            plan: Some("1/3 done"),
            session: Some("abc123"),
        });
        assert!(line.contains("anthropic/claude"));
        assert!(line.contains("ctx 42%"));
        assert!(line.contains("1200 in / 340 out"));
        assert!(line.contains("working"));
        assert!(line.contains("1/3 done"));
        assert!(line.contains("abc123"));
    }

    #[test]
    fn code_highlighting_handles_unknown_language() {
        let spans = highlight_code("hello world", "");
        assert_eq!(spans, vec![Span::new("hello world", StyleKey::CodeBlock)]);
    }
}

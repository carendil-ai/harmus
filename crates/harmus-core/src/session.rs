//! Sessions: creation, message history, and JSONL persistence under
//! `.harmus/sessions/`.

use crate::context::ContextFile;
use crate::types::{Message, Usage};
use crate::util::short_id;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// A live session.
pub struct Session {
    pub id: String,
    pub cwd: PathBuf,
    pub root: PathBuf,
    model_id: Mutex<String>,
    messages: Mutex<Vec<Message>>,
    pub context_files: Vec<ContextFile>,
    pub system_prompt: String,
    file: Mutex<Option<std::fs::File>>,
    pub cancel: Arc<AtomicBool>,
    /// Cumulative usage across the session.
    pub usage: Mutex<Usage>,
    /// Path of the JSONL transcript.
    pub path: PathBuf,
}

impl Session {
    /// Push a message into the history (and persist it).
    pub fn push_message(&self, m: Message) {
        self.persist_message(&m);
        self.messages.lock().unwrap().push(m);
    }

    /// Append to history without persisting (for resume).
    pub fn restore_message(&self, m: Message) {
        self.messages.lock().unwrap().push(m);
    }

    /// Read-only snapshot of the history.
    pub fn message_count(&self) -> usize {
        self.messages.lock().unwrap().len()
    }

    /// The session's current model id.
    pub fn model_id(&self) -> String {
        self.model_id.lock().unwrap().clone()
    }

    /// Switch the model mid-session.
    pub fn set_model_id(&self, id: &str) {
        *self.model_id.lock().unwrap() = id.to_string();
    }

    /// Lock the message history (the agent loop holds this during model
    /// calls; no other lock path exists).
    pub(crate) fn lock_messages(&self) -> std::sync::MutexGuard<'_, Vec<Message>> {
        self.messages.lock().unwrap()
    }

    /// Create a session, writing the header line to the JSONL transcript.
    pub fn new(
        cwd: PathBuf,
        root: PathBuf,
        model_id: String,
        context_files: Vec<ContextFile>,
        system_prompt: String,
    ) -> Session {
        let id = format!("{}-{}", crate::util::timestamp_compact(), short_id());
        let dir = root.join(".harmus").join("sessions");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{id}.jsonl"));

        let header = serde_json::json!({
            "type": "session",
            "id": id,
            "createdAt": crate::util::timestamp_iso(),
            "cwd": cwd.to_string_lossy(),
            "model": model_id,
            "product": format!("{} v{} by {}", crate::PRODUCT, crate::VERSION, crate::VENDOR),
        });
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{header}");
        }

        Session {
            id,
            cwd,
            root,
            model_id: Mutex::new(model_id),
            messages: Mutex::new(Vec::new()),
            context_files,
            system_prompt,
            file: Mutex::new(None),
            cancel: Arc::new(AtomicBool::new(false)),
            usage: Mutex::new(Usage::default()),
            path,
        }
    }

    /// Append one record to the transcript.
    pub fn append_record(&self, record: &Value) {
        let mut guard = self.file.lock().unwrap();
        if guard.is_none() {
            *guard = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
                .ok();
        }
        if let Some(f) = guard.as_mut() {
            let _ = writeln!(f, "{record}");
        }
    }

    pub fn persist_message(&self, m: &Message) {
        let record = serde_json::json!({
            "type": "message",
            "role": m.role.to_string(),
            "content": m.content,
        });
        self.append_record(&record);
    }

    pub fn add_usage(&self, u: Usage) {
        self.usage.lock().unwrap().add(u);
    }
}

/// A summarized session on disk.
#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub id: String,
    pub path: PathBuf,
    pub model: String,
    pub created_at: String,
    pub cwd: String,
    pub message_count: usize,
    /// First user message text, as a preview.
    pub preview: String,
}

/// List saved sessions under a project root, newest first.
pub fn list_sessions(root: &Path) -> Vec<SessionSummary> {
    let dir = root.join(".harmus").join("sessions");
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        if let Some(sum) = summarize(&path) {
            out.push(sum);
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

fn summarize(path: &Path) -> Option<SessionSummary> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut id = path.file_stem()?.to_string_lossy().to_string();
    let mut model = String::new();
    let mut created_at = String::new();
    let mut cwd = String::new();
    let mut count = 0usize;
    let mut preview = String::new();
    for line in text.lines() {
        let v: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        match v.get("type").and_then(Value::as_str) {
            Some("session") => {
                id = v.get("id").and_then(Value::as_str).unwrap_or(&id).to_string();
                model = v.get("model").and_then(Value::as_str).unwrap_or_default().to_string();
                created_at = v.get("createdAt").and_then(Value::as_str).unwrap_or_default().to_string();
                cwd = v.get("cwd").and_then(Value::as_str).unwrap_or_default().to_string();
            }
            Some("message") => {
                count += 1;
                if preview.is_empty() && v.get("role").and_then(Value::as_str) == Some("user") {
                    preview = v
                        .pointer("/content/0/text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .chars()
                        .take(80)
                        .collect();
                }
            }
            _ => {}
        }
    }
    Some(SessionSummary { id, path: path.to_path_buf(), model, created_at, cwd, message_count: count, preview })
}

/// Read a session transcript back into messages (for resume).
pub fn load_messages(path: &Path) -> Result<Vec<Message>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read session: {e}"))?;
    let mut out = Vec::new();
    for line in text.lines() {
        let v: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if v.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let role = match v.get("role").and_then(Value::as_str) {
            Some("user") => crate::types::Role::User,
            Some("assistant") => crate::types::Role::Assistant,
            _ => continue,
        };
        let content: Vec<crate::types::ContentBlock> =
            v.get("content").cloned().unwrap_or_default().as_array().map(|a| a.to_vec()).map(|vals| {
                vals.into_iter().filter_map(|c| serde_json::from_value(c).ok()).collect()
            }).unwrap_or_default();
        out.push(Message { role, content });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ContentBlock;

    #[test]
    fn session_roundtrip() {
        let root = std::env::temp_dir().join(format!("harmus-sess-{}", crate::util::short_id()));
        let s = Session::new(root.clone(), root.clone(), "mock/echo".into(), vec![], "sys".into());
        let m = Message::user_text("hello");
        s.persist_message(&m);

        let listed = list_sessions(&root);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].preview, "hello");
        assert_eq!(listed[0].model, "mock/echo");

        let loaded = load_messages(&s.path).unwrap();
        assert_eq!(loaded.len(), 1);
        assert!(matches!(&loaded[0].content[0], ContentBlock::Text { text } if text == "hello"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

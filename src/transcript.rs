use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

const TAIL_BYTES: u64 = 768 * 1024;

#[derive(Default, Debug)]
pub struct Tail {
    pub last_text: Option<String>,
    pub context_tokens: Option<u64>,
    pub title: Option<String>,
    pub interrupted: bool,
}

pub fn read_tail(path: &str) -> Tail {
    let mut out = Tail::default();
    let Ok(mut f) = File::open(path) else { return out };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(TAIL_BYTES);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return out;
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return out;
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }

    let mut saw_turn = false;
    for line in lines.iter().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
        let sidechain = v.get("isSidechain").and_then(Value::as_bool).unwrap_or(false);
        match ty {
            "ai-title" if out.title.is_none() => {
                out.title = v.get("aiTitle").and_then(Value::as_str).map(str::to_string);
            }
            "user" if !sidechain && !saw_turn => {
                saw_turn = true;
                out.interrupted = content_text(&v["message"]["content"])
                    .map(|t| t.contains("[Request interrupted by user"))
                    .unwrap_or(false);
            }
            "assistant" if !sidechain => {
                saw_turn = true;
                if out.context_tokens.is_none() {
                    let u = &v["message"]["usage"];
                    if u.is_object() {
                        let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
                        out.context_tokens = Some(
                            n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens"),
                        );
                    }
                }
                if out.last_text.is_none() {
                    out.last_text = content_text(&v["message"]["content"]).filter(|t| !t.trim().is_empty());
                }
            }
            _ => {}
        }
        if out.title.is_some() && out.context_tokens.is_some() && out.last_text.is_some() {
            break;
        }
    }
    out
}

fn content_text(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter(|i| i.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|i| i.get("text").and_then(Value::as_str))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        _ => None,
    }
}

pub fn shorten(s: &str, max: usize) -> String {
    let flat: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let mut t: String = flat.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

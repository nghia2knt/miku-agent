use crate::transcript::shorten;
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

const DETAIL_MAX: usize = 2400;
const RESULT_MAX_CHARS: usize = 1200;
const RESULT_MAX_LINES: usize = 14;

#[derive(Clone, Serialize)]
pub struct ToolCall {
    pub id: String,
    pub kind: &'static str,
    pub name: String,
    pub summary: String,
    pub detail: Option<String>,
    pub path: Option<String>,
    pub status: &'static str,
    pub result: Option<String>,
    pub result_lines: usize,
}

pub enum Event {
    User { text: String, ts: i64 },
    Assistant { text: String, ts: i64 },
    Tool { call: ToolCall, ts: i64 },
    ToolResult { id: String, is_error: bool, text: String },
    System { text: String, ts: i64 },
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max).collect();
        t.push_str("\n…");
        t
    }
}

fn base(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string())
}

fn todo_lines(input: &Value) -> (String, String) {
    let todos = input.get("todos").and_then(Value::as_array).cloned().unwrap_or_default();
    let done = todos.iter().filter(|t| t["status"] == "completed").count();
    let lines: Vec<String> = todos
        .iter()
        .map(|t| {
            let mark = match t["status"].as_str() {
                Some("completed") => "☑",
                Some("in_progress") => "◐",
                _ => "☐",
            };
            format!("{mark} {}", t["content"].as_str().unwrap_or(""))
        })
        .collect();
    (tr!("feed.todo_done", done = done, total = todos.len()), lines.join("\n"))
}

pub fn todo_status(input: &Value) -> Option<String> {
    let todos = input.get("todos").and_then(Value::as_array)?;
    let done = todos.iter().filter(|t| t["status"] == "completed").count();
    let current = todos
        .iter()
        .find(|t| t["status"] == "in_progress")
        .and_then(|t| t["activeForm"].as_str().or(t["content"].as_str()))
        .map(|c| format!(" · {}", shorten(c, 60)))
        .unwrap_or_default();
    Some(format!("{done}/{}{current}", todos.len()))
}

pub fn tool_info(name: &str, input: &Value) -> (&'static str, String, Option<String>) {
    let get = |k: &str| input.get(k).and_then(Value::as_str).map(str::to_string);
    let file = get("file_path").or_else(|| get("notebook_path")).or_else(|| get("path"));
    match name {
        "Skill" => {
            let skill = get("skill").or_else(|| get("command")).unwrap_or_else(|| "skill".into());
            ("skill", skill, get("args"))
        }
        "Task" | "Agent" => {
            let kind = get("subagent_type").map(|t| format!("{t}: ")).unwrap_or_default();
            ("agent", format!("{kind}{}", get("description").unwrap_or_default()), get("prompt").map(|p| clip(&p, DETAIL_MAX)))
        }
        "TodoWrite" => {
            let (summary, lines) = todo_lines(input);
            ("todo", summary, Some(lines))
        }
        "Bash" => (
            "tool",
            shorten(&get("command").unwrap_or_default(), 120),
            get("command").map(|c| {
                let d = get("description").map(|d| format!("# {d}\n")).unwrap_or_default();
                clip(&format!("{d}{c}"), DETAIL_MAX)
            }),
        ),
        "Edit" | "MultiEdit" => {
            let diff = match (get("old_string"), get("new_string")) {
                (Some(o), Some(n)) => {
                    let minus: Vec<String> = o.lines().map(|l| format!("- {l}")).collect();
                    let plus: Vec<String> = n.lines().map(|l| format!("+ {l}")).collect();
                    Some(clip(&format!("{}\n{}", minus.join("\n"), plus.join("\n")), DETAIL_MAX))
                }
                _ => None,
            };
            ("tool", file.as_deref().map(base).unwrap_or_default(), diff)
        }
        "Write" => (
            "tool",
            file.as_deref().map(base).unwrap_or_default(),
            get("content").map(|c| clip(&c, DETAIL_MAX)),
        ),
        "Read" | "NotebookEdit" | "LS" => ("tool", file.as_deref().map(base).unwrap_or_default(), file),
        "Grep" | "Glob" => (
            "tool",
            shorten(&get("pattern").unwrap_or_default(), 80),
            get("path").map(|p| tr!("feed.in_path", path = p)),
        ),
        "WebFetch" => ("tool", shorten(&get("url").unwrap_or_default(), 90), get("prompt")),
        "WebSearch" => ("tool", shorten(&get("query").unwrap_or_default(), 90), None),
        _ => {
            let compact = serde_json::to_string(input).unwrap_or_default();
            let summary = shorten(&compact, 90);
            let detail = serde_json::to_string_pretty(input).ok().map(|d| clip(&d, DETAIL_MAX));
            ("tool", if compact == "{}" { String::new() } else { summary }, detail)
        }
    }
}

pub fn display_name(name: &str) -> String {
    name.strip_prefix("mcp__").map(|n| n.replace("__", " · ")).unwrap_or_else(|| name.to_string())
}

pub fn activity(name: &str, input: &Value) -> String {
    let (kind, summary, _) = tool_info(name, input);
    let label = match kind {
        "skill" => "⚡ Skill".to_string(),
        "agent" => "🤖 Agent".to_string(),
        "todo" => "📝 Todo".to_string(),
        _ => display_name(name),
    };
    if summary.is_empty() {
        label
    } else {
        format!("{label}: {}", shorten(&summary, 80))
    }
}

fn ts_of(v: &Value) -> i64 {
    v.get("timestamp")
        .and_then(Value::as_str)
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map(|d| d.timestamp_millis())
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis())
}

fn result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|i| match i.get("type").and_then(Value::as_str) {
                Some("text") => i.get("text").and_then(Value::as_str).map(str::to_string),
                Some("image") => Some(tr!("feed.image")),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let a = s.find(open)? + open.len();
    let b = s[a..].find(close)? + a;
    Some(s[a..b].trim())
}

fn user_text(text: &str) -> Option<Event> {
    let t = text.trim();
    if t.is_empty() || t.starts_with("<system-reminder>") || t.starts_with("Caveat:") {
        return None;
    }
    if let Some(cmd) = between(t, "<command-name>", "</command-name>") {
        let args = between(t, "<command-args>", "</command-args>").unwrap_or("");
        return Some(Event::User { text: format!("{cmd} {args}").trim().to_string(), ts: 0 });
    }
    if let Some(out) = between(t, "<local-command-stdout>", "</local-command-stdout>") {
        return (!out.is_empty()).then(|| Event::System { text: shorten(out, 300), ts: 0 });
    }
    if t.starts_with("[Request interrupted by user") {
        return Some(Event::System { text: tr!("feed.interrupted"), ts: 0 });
    }
    Some(Event::User { text: clip(t, 6000), ts: 0 })
}

fn with_ts(e: Event, ts: i64) -> Event {
    match e {
        Event::User { text, .. } => Event::User { text, ts },
        Event::System { text, .. } => Event::System { text, ts },
        other => other,
    }
}

pub fn parse_line(line: &[u8]) -> Vec<Event> {
    let Ok(v) = serde_json::from_slice::<Value>(line) else { return vec![] };
    if v.get("isSidechain").and_then(Value::as_bool).unwrap_or(false) {
        return vec![];
    }
    let ts = ts_of(&v);
    let content = &v["message"]["content"];
    match v.get("type").and_then(Value::as_str) {
        Some("user") => {
            if v.get("isMeta").and_then(Value::as_bool).unwrap_or(false) {
                return vec![];
            }
            match content {
                Value::String(s) => user_text(s).map(|e| with_ts(e, ts)).into_iter().collect(),
                Value::Array(items) => {
                    let mut out = Vec::new();
                    let mut texts = Vec::new();
                    for i in items {
                        match i.get("type").and_then(Value::as_str) {
                            Some("tool_result") => {
                                let text = result_text(&i["content"]);
                                out.push(Event::ToolResult {
                                    id: i["tool_use_id"].as_str().unwrap_or("").to_string(),
                                    is_error: i.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                                    text,
                                });
                            }
                            Some("text") => texts.push(i["text"].as_str().unwrap_or("").to_string()),
                            Some("image") => texts.push(tr!("feed.image")),
                            _ => {}
                        }
                    }
                    if !texts.is_empty() {
                        if let Some(e) = user_text(&texts.join("\n")) {
                            out.push(with_ts(e, ts));
                        }
                    }
                    out
                }
                _ => vec![],
            }
        }
        Some("assistant") => {
            let Value::Array(items) = content else { return vec![] };
            items
                .iter()
                .filter_map(|i| match i.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let text = i["text"].as_str().unwrap_or("").trim().to_string();
                        (!text.is_empty()).then(|| Event::Assistant { text: clip(&text, 20000), ts })
                    }
                    Some("tool_use") => {
                        let name = i["name"].as_str().unwrap_or("tool");
                        let (kind, summary, detail) = tool_info(name, &i["input"]);
                        Some(Event::Tool {
                            call: ToolCall {
                                id: i["id"].as_str().unwrap_or("").to_string(),
                                kind,
                                name: display_name(name),
                                summary,
                                detail,
                                path: ["file_path", "notebook_path"].iter().find_map(|k| i["input"].get(*k).and_then(Value::as_str)).map(str::to_string),
                                status: "running",
                                result: None,
                                result_lines: 0,
                            },
                            ts,
                        })
                    }
                    _ => None,
                })
                .collect()
        }
        _ => vec![],
    }
}

pub fn finish(call: &mut ToolCall, is_error: bool, text: &str) {
    call.status = if is_error { "error" } else { "ok" };
    let lines: Vec<&str> = text.lines().collect();
    call.result_lines = lines.len();
    let head = lines.iter().take(RESULT_MAX_LINES).cloned().collect::<Vec<_>>().join("\n");
    let head = clip(&head, RESULT_MAX_CHARS);
    call.result = (!head.trim().is_empty()).then_some(head);
}

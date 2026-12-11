use crate::sessions::AppState;
use serde_json::{json, Map, Value};
use std::sync::atomic::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub multi: bool,
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Perm {
    pub tool: String,
    pub subject: String,
    pub detail: String,
    pub plan: bool,
    pub rules: Vec<String>,
    suggestions: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Questions(Vec<Question>),
    Permission(Perm),
    Trust(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Allow,
    Always,
    AcceptEdits,
    Deny(String),
}

pub struct Ask {
    pub id: u64,
    pub sid: String,
    pub kind: Kind,
    input: Value,
    req: Option<tiny_http::Request>,
    dialog_seen: bool,
    gone_at: Option<std::time::Instant>,
}

#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub picked: Vec<Vec<bool>>,
    pub other_on: Vec<bool>,
    pub other: Vec<String>,
    pub cursor: (usize, usize),
}

impl Draft {
    pub fn new(questions: &[Question]) -> Self {
        Self {
            picked: questions.iter().map(|q| vec![false; q.options.len()]).collect(),
            other_on: vec![false; questions.len()],
            other: vec![String::new(); questions.len()],
            cursor: (0, 0),
        }
    }

    pub fn toggle(&mut self, q: &Question, qi: usize, oi: usize) {
        if q.multi {
            self.picked[qi][oi] = !self.picked[qi][oi];
        } else {
            self.picked[qi].iter_mut().enumerate().for_each(|(i, p)| *p = i == oi);
            self.other_on[qi] = false;
        }
    }

    pub fn set_other(&mut self, q: &Question, qi: usize, on: bool) {
        self.other_on[qi] = on;
        if on && !q.multi {
            self.picked[qi].iter_mut().for_each(|p| *p = false);
        }
    }

    pub fn answer(&self, q: &Question, qi: usize) -> Option<String> {
        let mut parts: Vec<String> = q.options.iter().zip(&self.picked[qi]).filter(|(_, p)| **p).map(|(o, _)| o.label.clone()).collect();
        let other = self.other[qi].trim();
        if self.other_on[qi] && !other.is_empty() {
            parts.push(other.to_string());
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    pub fn answers(&self, questions: &[Question]) -> Option<Map<String, Value>> {
        let mut out = Map::new();
        for (qi, q) in questions.iter().enumerate() {
            out.insert(q.question.clone(), Value::String(self.answer(q, qi)?));
        }
        Some(out)
    }

    pub fn move_cursor(&mut self, qs: &[Question], down: bool) {
        let (qi, row) = self.cursor;
        let rows = qs[qi].options.len() + 1;
        self.cursor = match (down, row) {
            (true, r) if r + 1 < rows => (qi, r + 1),
            (true, _) if qi + 1 < qs.len() => (qi + 1, 0),
            (false, r) if r > 0 => (qi, r - 1),
            (false, _) if qi > 0 => (qi - 1, qs[qi - 1].options.len()),
            _ => self.cursor,
        };
    }

    pub fn jump_question(&mut self, qs: &[Question], forward: bool) {
        let qi = self.cursor.0;
        let next = if forward { (qi + 1) % qs.len() } else { (qi + qs.len() - 1) % qs.len() };
        self.cursor = (next, 0);
    }

    pub fn activate(&mut self, qs: &[Question], row: usize) -> bool {
        let qi = self.cursor.0;
        let q = &qs[qi];
        self.cursor.1 = row;
        if row < q.options.len() {
            self.toggle(q, qi, row);
            false
        } else {
            let on = !(self.other_on[qi] && q.multi);
            self.set_other(q, qi, on);
            on
        }
    }

    pub fn is_on(&self, qs: &[Question], qi: usize, row: usize) -> bool {
        if row < qs[qi].options.len() {
            self.picked[qi][row]
        } else {
            self.other_on[qi]
        }
    }

    pub fn next_unanswered(&self, qs: &[Question]) -> Option<usize> {
        let qi = self.cursor.0;
        (0..qs.len()).map(|i| (qi + 1 + i) % qs.len()).find(|&i| self.answer(&qs[i], i).is_none())
    }
}

pub fn parse(input: &Value) -> Option<Vec<Question>> {
    let qs = input.get("questions")?.as_array()?;
    let out: Vec<Question> = qs
        .iter()
        .filter_map(|q| {
            let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            let options: Vec<Choice> = q
                .get("options")?
                .as_array()?
                .iter()
                .map(|o| Choice { label: text(o, "label"), description: text(o, "description") })
                .filter(|o| !o.label.is_empty())
                .collect();
            let question = text(q, "question");
            (!question.is_empty() && !options.is_empty()).then(|| Question {
                question,
                header: text(q, "header"),
                multi: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
                options,
            })
        })
        .collect();
    (!out.is_empty() && out.len() == qs.len()).then_some(out)
}

pub fn reply(input: &Value, answers: Map<String, Value>) -> Value {
    let mut updated = input.clone();
    updated["answers"] = Value::Object(answers);
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "updatedInput": updated
        }
    })
}

fn clip(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = all.iter().take(lines).map(|l| l.chars().take(400).collect()).collect();
    if all.len() > lines {
        out.push(format!("… (+{} lines)", all.len() - lines));
    }
    out.join("\n")
}

fn diff(old: &str, new: &str) -> String {
    let mut out: Vec<String> = old.lines().map(|l| format!("- {l}")).collect();
    out.extend(new.lines().map(|l| format!("+ {l}")));
    out.join("\n")
}

fn rule_text(s: &Value) -> Vec<String> {
    let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    match s.get("type").and_then(Value::as_str) {
        Some("addRules" | "replaceRules") => s
            .get("rules")
            .and_then(Value::as_array)
            .map(|rs| {
                rs.iter()
                    .map(|r| match str_of(r, "ruleContent") {
                        c if c.is_empty() => str_of(r, "toolName"),
                        c => format!("{}({c})", str_of(r, "toolName")),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Some("addDirectories") => s
            .get("directories")
            .and_then(Value::as_array)
            .map(|ds| ds.iter().filter_map(Value::as_str).map(|d| format!("dir {d}")).collect())
            .unwrap_or_default(),
        Some("setMode") => vec![format!("mode {}", str_of(s, "mode"))],
        _ => vec![],
    }
}

pub fn parse_perm(tool: &str, input: &Value, suggestions: &Value) -> Perm {
    let f = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let (subject, detail) = match tool {
        "Bash" => (f("command"), f("description")),
        "Edit" => (f("file_path"), clip(&diff(&f("old_string"), &f("new_string")), 40)),
        "MultiEdit" => {
            let edits = input.get("edits").and_then(Value::as_array).cloned().unwrap_or_default();
            let text = edits
                .iter()
                .map(|e| {
                    let g = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
                    diff(&g("old_string"), &g("new_string"))
                })
                .collect::<Vec<_>>()
                .join("\n…\n");
            (f("file_path"), clip(&text, 40))
        }
        "Write" => (f("file_path"), clip(&f("content"), 30)),
        "NotebookEdit" => (f("notebook_path"), clip(&f("new_source"), 30)),
        "WebFetch" => (f("url"), f("prompt")),
        "WebSearch" => (f("query"), String::new()),
        "ExitPlanMode" => (String::new(), f("plan")),
        "Read" => (f("file_path"), String::new()),
        "Glob" | "Grep" => (f("pattern"), f("path")),
        _ => (String::new(), clip(&serde_json::to_string_pretty(input).unwrap_or_default(), 30)),
    };
    let suggestions = suggestions.as_array().cloned().unwrap_or_default();
    Perm {
        tool: tool.to_string(),
        subject,
        detail,
        plan: tool == "ExitPlanMode",
        rules: suggestions.iter().flat_map(rule_text).collect(),
        suggestions,
    }
}

pub fn perm_reply(input: &Value, perm: &Perm, decision: &Decision) -> Value {
    let mut d = match decision {
        Decision::Deny(msg) => {
            let msg = msg.trim();
            if msg.is_empty() {
                json!({ "behavior": "deny", "message": "The user denied this request.", "interrupt": true })
            } else {
                json!({ "behavior": "deny", "message": msg })
            }
        }
        _ => json!({ "behavior": "allow" }),
    };
    if perm.plan && !matches!(decision, Decision::Deny(_)) {
        d["updatedInput"] = input.clone();
    }
    match decision {
        Decision::Always if !perm.suggestions.is_empty() => d["updatedPermissions"] = Value::Array(perm.suggestions.clone()),
        Decision::AcceptEdits => d["updatedPermissions"] = json!([{ "type": "setMode", "mode": "acceptEdits", "destination": "session" }]),
        _ => {}
    }
    json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": d } })
}

pub fn push(state: &AppState, sid: &str, input: Value, req: tiny_http::Request) {
    match parse(&input) {
        Some(qs) => insert(state, sid, Kind::Questions(qs), input, req),
        None => {
            let _ = req.respond(tiny_http::Response::empty(204));
        }
    }
}

pub fn push_perm(state: &AppState, sid: &str, payload: &Value, req: tiny_http::Request) {
    let tool = payload.get("tool_name").and_then(Value::as_str).unwrap_or_default();
    if tool.is_empty() || tool == "AskUserQuestion" {
        let _ = req.respond(tiny_http::Response::empty(204));
        return;
    }
    let input = payload.get("tool_input").cloned().unwrap_or(Value::Null);
    let perm = parse_perm(tool, &input, payload.get("permission_suggestions").unwrap_or(&Value::Null));
    insert(state, sid, Kind::Permission(perm), input, req);
}

pub fn is_trust_dialog(screen: &str) -> bool {
    let t = screen.to_lowercase();
    t.contains("do you trust") || t.contains("trust the files") || t.contains("trust this folder")
}

static TRUST_DISMISSED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn dismiss_trust(state: &AppState, id: u64) {
    if let Some(a) = take(state, id) {
        TRUST_DISMISSED.lock().unwrap().push(a.sid);
    }
    state.notify();
}

pub fn push_trust(state: &AppState, sid: &str, folder: &str) {
    if TRUST_DISMISSED.lock().unwrap().iter().any(|s| s == sid) {
        return;
    }
    if state.asks.lock().unwrap().iter().any(|a| a.sid == sid && matches!(a.kind, Kind::Trust(_))) {
        return;
    }
    insert_with(state, sid, Kind::Trust(folder.to_string()), Value::Null, None);
}

pub fn drop_trust(state: &AppState, sid: &str) {
    TRUST_DISMISSED.lock().unwrap().retain(|s| s != sid);
    let mut asks = state.asks.lock().unwrap();
    let before = asks.len();
    asks.retain(|a| !(a.sid == sid && matches!(a.kind, Kind::Trust(_))));
    let changed = asks.len() != before;
    drop(asks);
    if changed {
        state.notify();
    }
}

pub fn trust_keys(screen: &str, yes: bool) -> Option<Vec<&'static [u8]>> {
    let lines: Vec<String> = screen.lines().map(|l| l.trim().to_lowercase()).collect();
    let opts: Vec<&String> = lines
        .iter()
        .filter(|l| {
            let body = l.trim_start_matches(['❯', '>', ' ']).trim_start_matches(|c: char| c.is_ascii_digit() || c == '.').trim();
            body.starts_with("yes") || body.starts_with("no")
        })
        .collect();
    let cur = opts.iter().position(|l| l.starts_with('❯') || l.starts_with('>'))?;
    let want = opts.iter().position(|l| {
        let body = l.trim_start_matches(['❯', '>', ' ']).trim_start_matches(|c: char| c.is_ascii_digit() || c == '.').trim();
        if yes { body.starts_with("yes") } else { body.starts_with("no") }
    })?;
    let mut keys: Vec<&'static [u8]> = vec![];
    let step: &'static [u8] = if want > cur { b"\x1b[B" } else { b"\x1b[A" };
    keys.extend(std::iter::repeat_n(step, want.abs_diff(cur)));
    keys.push(b"\r");
    Some(keys)
}

pub fn answer_trust(state: &std::sync::Arc<AppState>, id: u64, yes: bool) -> Result<(), String> {
    let sid = state.asks.lock().unwrap().iter().find(|a| a.id == id).map(|a| a.sid.clone()).ok_or("gone")?;
    let screen = crate::sessions::screen_text(state, &sid).unwrap_or_default();
    let keys = trust_keys(&screen, yes).ok_or_else(|| "trust menu not found".to_string())?;
    take(state, id);
    state.notify();
    let st = state.clone();
    std::thread::spawn(move || {
        for k in keys {
            let _ = crate::sessions::write(&st, &sid, k);
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    });
    Ok(())
}

fn insert(state: &AppState, sid: &str, kind: Kind, input: Value, req: tiny_http::Request) {
    insert_with(state, sid, kind, input, Some(req));
}

pub fn native_terminal(state: &AppState) -> bool {
    state.config.lock().unwrap().project.chat_terminal
}

pub fn clear_all(state: &AppState) {
    let ids: Vec<u64> = state.asks.lock().unwrap().iter().map(|a| a.id).collect();
    for id in ids {
        skip(state, id);
    }
}

fn insert_with(state: &AppState, sid: &str, kind: Kind, input: Value, req: Option<tiny_http::Request>) {
    if native_terminal(state) {
        if let Some(r) = req {
            let _ = r.respond(tiny_http::Response::empty(204));
        }
        return;
    }
    let id = state.ask_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let mut asks = state.asks.lock().unwrap();
    for old in asks.iter_mut().filter(|a| a.sid == sid) {
        if let Some(r) = old.req.take() {
            let _ = r.respond(tiny_http::Response::empty(204));
        }
    }
    asks.retain(|a| a.sid != sid);
    asks.push(Ask { id, sid: sid.to_string(), kind, input, req, dialog_seen: false, gone_at: None });
    drop(asks);
    state.notify();
}

pub fn pending(state: &AppState, sid: &str) -> Option<(u64, Kind)> {
    state.asks.lock().unwrap().iter().find(|a| a.sid == sid).map(|a| (a.id, a.kind.clone()))
}

pub fn latest(state: &AppState) -> Option<(u64, String)> {
    state.asks.lock().unwrap().iter().max_by_key(|a| a.id).map(|a| (a.id, a.sid.clone()))
}

fn take(state: &AppState, id: u64) -> Option<Ask> {
    let mut asks = state.asks.lock().unwrap();
    let i = asks.iter().position(|a| a.id == id)?;
    Some(asks.remove(i))
}

fn resume(state: &AppState, sid: &str) {
    state.update(sid, |s| {
        if s.status == crate::sessions::Status::NeedsInput && !s.screen_prompt {
            s.status = crate::sessions::Status::Working;
            s.unseen = false;
            s.notice = None;
        }
    });
}

fn respond_json(state: &AppState, id: u64, body: impl FnOnce(&Ask) -> Option<Value>) {
    if let Some(mut a) = take(state, id) {
        resume(state, &a.sid);
        if let Some(r) = a.req.take() {
            match body(&a) {
                Some(v) => {
                    let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
                    let _ = r.respond(tiny_http::Response::from_string(v.to_string()).with_header(header));
                }
                None => {
                    let _ = r.respond(tiny_http::Response::empty(204));
                }
            }
        }
    }
    state.notify();
}

pub fn answer(state: &AppState, id: u64, answers: Map<String, Value>) {
    respond_json(state, id, |a| Some(reply(&a.input, answers)));
}

pub fn decide(state: &AppState, id: u64, decision: Decision) {
    respond_json(state, id, |a| match &a.kind {
        Kind::Permission(p) => Some(perm_reply(&a.input, p, &decision)),
        _ => None,
    });
}

pub fn skip(state: &AppState, id: u64) {
    if let Some(mut a) = take(state, id) {
        if let Some(r) = a.req.take() {
            let _ = r.respond(tiny_http::Response::empty(204));
        }
    }
    state.notify();
}

pub fn drop_tool(state: &AppState, sid: &str, tool: &str) {
    let ids: Vec<u64> = state
        .asks
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.sid == sid)
        .filter(|a| match &a.kind {
            Kind::Permission(p) => p.tool == tool,
            Kind::Questions(_) => tool == "AskUserQuestion",
            Kind::Trust(_) => false,
        })
        .map(|a| a.id)
        .collect();
    for id in ids {
        skip(state, id);
    }
}

pub fn shows_dialog(screen: &str) -> bool {
    let tail: Vec<&str> = screen.lines().rev().take(40).collect();
    let text = tail.join("\n").to_lowercase();
    ["do you want to", "would you like to proceed", "don't ask again", "esc to cancel", "enter to confirm"].iter().any(|m| text.contains(m))
}

pub fn watch_terminal(state: &AppState) {
    let pending: Vec<(u64, String)> =
        state.asks.lock().unwrap().iter().filter(|a| matches!(a.kind, Kind::Permission(_))).map(|a| (a.id, a.sid.clone())).collect();
    let mut gone: Vec<(u64, String)> = vec![];
    for (id, sid) in pending {
        let Some(text) = crate::sessions::screen_text(state, &sid) else { continue };
        let shown = shows_dialog(&text);
        let mut asks = state.asks.lock().unwrap();
        let Some(a) = asks.iter_mut().find(|a| a.id == id) else { continue };
        if shown {
            a.dialog_seen = true;
            a.gone_at = None;
        } else if a.dialog_seen {
            let at = *a.gone_at.get_or_insert_with(std::time::Instant::now);
            if at.elapsed() > std::time::Duration::from_millis(700) {
                gone.push((id, sid.clone()));
            }
        }
    }
    for (id, sid) in gone {
        resume(state, &sid);
        skip(state, id);
    }
}

pub fn drop_for(state: &AppState, sid: &str) {
    let ids: Vec<u64> = state.asks.lock().unwrap().iter().filter(|a| a.sid == sid).map(|a| a.id).collect();
    for id in ids {
        skip(state, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Value {
        json!({"questions": [
            {"question": "Color?", "header": "Color", "multiSelect": false,
             "options": [{"label": "Red", "description": "warm"}, {"label": "Blue", "description": "cool"}]},
            {"question": "Extras?", "header": "Extras", "multiSelect": true,
             "options": [{"label": "Sound", "description": ""}, {"label": "Notify", "description": ""}]}
        ]})
    }

    #[test]
    fn builds_answers() {
        let input = input();
        let qs = parse(&input).unwrap();
        assert_eq!(qs.len(), 2);
        assert!(qs[1].multi);
        let mut d = Draft::new(&qs);
        assert!(d.answers(&qs).is_none());
        d.toggle(&qs[0], 0, 0);
        d.toggle(&qs[0], 0, 1);
        d.toggle(&qs[1], 1, 0);
        d.toggle(&qs[1], 1, 1);
        d.set_other(&qs[1], 1, true);
        d.other[1] = " màu khác ".into();
        let a = d.answers(&qs).unwrap();
        assert_eq!(a["Color?"], "Blue");
        assert_eq!(a["Extras?"], "Sound, Notify, màu khác");
        d.set_other(&qs[0], 0, true);
        assert!(d.answers(&qs).is_none());
        d.other[0] = "Green".into();
        assert_eq!(d.answers(&qs).unwrap()["Color?"], "Green");
        let r = reply(&input, d.answers(&qs).unwrap());
        assert_eq!(r["hookSpecificOutput"]["permissionDecision"], "allow");
        assert_eq!(r["hookSpecificOutput"]["updatedInput"]["questions"], input["questions"]);
        assert_eq!(r["hookSpecificOutput"]["updatedInput"]["answers"]["Color?"], "Green");
    }

    #[test]
    fn keyboard_navigation() {
        let qs = parse(&input()).unwrap();
        let mut d = Draft::new(&qs);
        d.move_cursor(&qs, false);
        assert_eq!(d.cursor, (0, 0));
        d.move_cursor(&qs, true);
        d.move_cursor(&qs, true);
        assert_eq!(d.cursor, (0, 2));
        d.move_cursor(&qs, true);
        assert_eq!(d.cursor, (1, 0));
        d.move_cursor(&qs, false);
        assert_eq!(d.cursor, (0, 2));
        assert!(d.activate(&qs, 2));
        assert!(d.other_on[0]);
        assert!(!d.activate(&qs, 1));
        assert!(!d.other_on[0] && d.picked[0][1]);
        assert_eq!(d.next_unanswered(&qs), Some(1));
        d.jump_question(&qs, true);
        assert_eq!(d.cursor, (1, 0));
        d.activate(&qs, 0);
        d.activate(&qs, 1);
        assert!(d.is_on(&qs, 1, 0) && d.is_on(&qs, 1, 1));
        assert_eq!(d.next_unanswered(&qs), None);
        d.jump_question(&qs, true);
        assert_eq!(d.cursor, (0, 0));
    }

    #[test]
    fn permission_replies() {
        let input = json!({"command": "rm -rf node_modules", "description": "Remove deps"});
        let sugg = json!([{"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "rm -rf node_modules"}], "behavior": "allow", "destination": "localSettings"}]);
        let p = parse_perm("Bash", &input, &sugg);
        assert_eq!(p.subject, "rm -rf node_modules");
        assert_eq!(p.rules, vec!["Bash(rm -rf node_modules)".to_string()]);
        let allow = perm_reply(&input, &p, &Decision::Allow);
        assert_eq!(allow["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
        assert_eq!(allow["hookSpecificOutput"]["decision"], json!({"behavior": "allow"}));
        let always = perm_reply(&input, &p, &Decision::Always);
        assert_eq!(always["hookSpecificOutput"]["decision"]["updatedPermissions"], sugg);
        let deny = perm_reply(&input, &p, &Decision::Deny("use pnpm".into()));
        assert_eq!(deny["hookSpecificOutput"]["decision"], json!({"behavior": "deny", "message": "use pnpm"}));
        let stop = perm_reply(&input, &p, &Decision::Deny(" ".into()));
        assert_eq!(stop["hookSpecificOutput"]["decision"]["interrupt"], true);

        let plan_in = json!({"plan": "1. do it"});
        let plan = parse_perm("ExitPlanMode", &plan_in, &Value::Null);
        assert!(plan.plan && plan.rules.is_empty());
        let ok = perm_reply(&plan_in, &plan, &Decision::AcceptEdits);
        assert_eq!(ok["hookSpecificOutput"]["decision"]["updatedInput"], plan_in);
        assert_eq!(ok["hookSpecificOutput"]["decision"]["updatedPermissions"][0]["mode"], "acceptEdits");

        let edit = parse_perm("Edit", &json!({"file_path": "/a.rs", "old_string": "x", "new_string": "y"}), &Value::Null);
        assert_eq!(edit.detail, "- x\n+ y");
    }

    #[test]
    fn detects_permission_dialog() {
        assert!(shows_dialog("Bash command\n  rm x\nDo you want to proceed?\n❯ 1. Yes\n  2. No\nEsc to cancel"));
        assert!(!shows_dialog("⏺ Done.\n> "));
    }

    #[test]
    fn trust_menu_keys() {
        let new_style = "Accessing workspace:\n /tmp/x\n ❯ No, exit\n   Yes, I trust this folder\n enter to confirm · esc to cancel";
        assert!(is_trust_dialog(new_style));
        assert_eq!(trust_keys(new_style, true).unwrap(), vec![&b"\x1b[B"[..], &b"\r"[..]]);
        assert_eq!(trust_keys(new_style, false).unwrap(), vec![&b"\r"[..]]);
        let old_style = "Do you trust the files in this folder?\n ❯ 1. Yes, proceed\n   2. No, exit";
        assert_eq!(trust_keys(old_style, true).unwrap(), vec![&b"\r"[..]]);
        assert_eq!(trust_keys(old_style, false).unwrap(), vec![&b"\x1b[B"[..], &b"\r"[..]]);
        assert!(trust_keys("nothing here", true).is_none());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse(&json!({})).is_none());
        assert!(parse(&json!({"questions": [{"question": "x", "options": []}]})).is_none());
    }
}

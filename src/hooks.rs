use crate::notify;
use crate::sessions::{follow_transcript, last_is_assistant, now_ms, push_chat, screen_text, send_prompt, take_pending, AppState, Status};
use crate::transcript::{read_tail, shorten};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const EVENTS: &[&str] = &["SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse", "Notification", "Stop"];
const START_TIMEOUT_MS: i64 = 15_000;

pub fn write_settings(path: &Path) -> std::io::Result<()> {
    let mut hooks = serde_json::Map::new();
    for ev in EVENTS {
        let command = format!(
            "[ -n \"$MIKU_AGENT_PORT\" ] && curl -s -m 3 -o /dev/null -X POST \
             -H \"X-Miku-Token: $MIKU_AGENT_TOKEN\" -H 'Content-Type: application/json' \
             --data-binary @- \"http://127.0.0.1:$MIKU_AGENT_PORT/hook?sid=$MIKU_AGENT_SID&ev={ev}\" 2>/dev/null; exit 0"
        );
        let mut matcher = json!({ "hooks": [{ "type": "command", "command": command, "timeout": 5 }] });
        if matches!(*ev, "PreToolUse" | "PostToolUse") {
            matcher["matcher"] = json!("*");
        }
        let mut list = vec![matcher];
        if *ev == "PreToolUse" {
            let ask = "[ -n \"$MIKU_AGENT_PORT\" ] && curl -s -m 3550 -X POST \
                 -H \"X-Miku-Token: $MIKU_AGENT_TOKEN\" -H 'Content-Type: application/json' \
                 --data-binary @- \"http://127.0.0.1:$MIKU_AGENT_PORT/hook?sid=$MIKU_AGENT_SID&ev=Ask\" 2>/dev/null; exit 0";
            list.push(json!({ "matcher": "AskUserQuestion", "hooks": [{ "type": "command", "command": ask, "timeout": 3600 }] }));
        }
        hooks.insert(ev.to_string(), json!(list));
    }
    {
        let perm = "[ -n \"$MIKU_AGENT_PORT\" ] && curl -s -m 3550 -X POST \
             -H \"X-Miku-Token: $MIKU_AGENT_TOKEN\" -H 'Content-Type: application/json' \
             --data-binary @- \"http://127.0.0.1:$MIKU_AGENT_PORT/hook?sid=$MIKU_AGENT_SID&ev=Perm\" 2>/dev/null; exit 0";
        hooks.insert(
            "PermissionRequest".into(),
            json!([{ "matcher": "*", "hooks": [{ "type": "command", "command": perm, "timeout": 3600 }] }]),
        );
    }
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no parent"))?;
    std::fs::create_dir_all(dir)?;
    let script = crate::plan::write_script(dir)?;
    let quoted = format!("'{}'", script.to_string_lossy().replace('\'', "'\\''"));
    let settings = json!({
        "hooks": hooks,
        "statusLine": { "type": "command", "command": quoted, "padding": 0 }
    });
    std::fs::write(path, serde_json::to_string_pretty(&settings)?)
}

pub fn start_server(state: Arc<AppState>) -> Result<(), String> {
    let server = tiny_http::Server::http("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = server.server_addr().to_ip().map(|a| a.port()).ok_or("no port")?;
    state.hook_port.store(port, Ordering::SeqCst);
    let token = state.hook_token.clone();
    std::thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let ok = req.headers().iter().any(|h| h.field.equiv("X-Miku-Token") && h.value.as_str() == token);
            if !ok || req.method() != &tiny_http::Method::Post {
                let _ = req.respond(tiny_http::Response::empty(403));
                continue;
            }
            let (sid, ev) = parse_query(req.url());
            let mut body = String::new();
            let _ = req.as_reader().take(4 * 1024 * 1024).read_to_string(&mut body);
            let payload: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            if matches!(ev.as_deref(), Some("Ask" | "Perm")) {
                let Some(sid) = sid else {
                    let _ = req.respond(tiny_http::Response::empty(204));
                    continue;
                };
                let tool = payload.get("tool_name").and_then(Value::as_str).unwrap_or_default().to_string();
                if ev.as_deref() == Some("Ask") {
                    crate::ask::push(&state, &sid, payload.get("tool_input").cloned().unwrap_or(Value::Null), req);
                } else {
                    crate::ask::push_perm(&state, &sid, &payload, req);
                }
                if crate::ask::pending(&state, &sid).is_some() {
                    let msg = if ev.as_deref() == Some("Ask") { tr!("hook.asks_you") } else { tr!("hook.needs_permission", tool = tool) };
                    handle(&state, &sid, "Notification", &json!({ "message": msg }));
                }
                continue;
            }
            let _ = req.respond(tiny_http::Response::empty(204));
            if ev.as_deref() == Some("StatusLine") {
                if let (Some(sid), Some(pct)) = (sid.as_deref(), crate::plan::context_used(&payload)) {
                    let before = state.list().into_iter().find(|s| s.id == sid).and_then(|s| s.context_pct);
                    if before != Some(pct) {
                        state.update(sid, |s| s.context_pct = Some(pct));
                        state.notify();
                    }
                }
                if let Some(p) = crate::plan::parse(&payload, now_ms()) {
                    let changed = state.plan.lock().unwrap().as_ref().map(|o| o.five_hour != p.five_hour || o.seven_day != p.seven_day).unwrap_or(true);
                    crate::plan::save(&crate::sessions::app_dir(), &p);
                    *state.plan.lock().unwrap() = Some(p);
                    if changed {
                        state.notify();
                    }
                }
                continue;
            }
            if let (Some(sid), Some(ev)) = (sid, ev) {
                handle(&state, &sid, &ev, &payload);
            }
        }
    });
    Ok(())
}

fn parse_query(url: &str) -> (Option<String>, Option<String>) {
    let (mut sid, mut ev) = (None, None);
    if let Some((_, q)) = url.split_once('?') {
        for kv in q.split('&') {
            match kv.split_once('=') {
                Some(("sid", v)) => sid = Some(v.to_string()),
                Some(("ev", v)) => ev = Some(v.to_string()),
                _ => {}
            }
        }
    }
    (sid, ev)
}

fn str_field(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

fn handle(state: &Arc<AppState>, sid: &str, ev: &str, p: &Value) {
    let transcript = str_field(p, "transcript_path");
    let claude_sid = str_field(p, "session_id");
    let tool_name = p.get("tool_name").and_then(Value::as_str).unwrap_or("").to_string();
    let tool_input = p.get("tool_input").cloned().unwrap_or(Value::Null);
    if matches!(ev, "UserPromptSubmit" | "Stop") {
        crate::ask::drop_for(state, sid);
    } else if ev == "PostToolUse" {
        crate::ask::drop_tool(state, sid, &tool_name);
    }
    let updated = state.update(sid, |s| {
        if transcript.is_some() {
            s.transcript_path = transcript.clone();
        }
        if claude_sid.is_some() {
            s.claude_session_id = claude_sid.clone();
        }
        match ev {
            "SessionStart" => {
                if s.screen_prompt {
                    s.prev_status = Some(Status::Idle);
                } else if s.status == Status::Starting {
                    s.status = Status::Idle;
                }
                s.activity = None;
            }
            "UserPromptSubmit" => {
                s.status = Status::Working;
                s.screen_prompt = false;
                s.prev_status = None;
                s.unseen = false;
                s.notice = None;
                s.tool_count = 0;
                s.skill = None;
                s.last_prompt = str_field(p, "prompt").map(|t| shorten(&t, 300));
                s.activity = Some(tr!("detail.thinking"));
                s.turn_started_at = Some(now_ms());
            }
            "PreToolUse" => {
                if s.status != Status::Working {
                    s.status = Status::Working;
                    s.screen_prompt = false;
                    s.prev_status = None;
                    s.unseen = false;
                    s.notice = None;
                }
                s.tool_count += 1;
                s.activity = Some(crate::feed::activity(&tool_name, &tool_input));
                if tool_name == "Skill" {
                    s.skill = Some(crate::feed::tool_info(&tool_name, &tool_input).1);
                }
                if tool_name == "TodoWrite" {
                    s.todo = crate::feed::todo_status(&tool_input);
                }
            }
            "PostToolUse" => {
                if s.status == Status::NeedsInput {
                    s.status = Status::Working;
                    s.unseen = false;
                    s.notice = None;
                }
            }
            "Notification" => {
                let msg = str_field(p, "message").unwrap_or_else(|| tr!("hook.needs_you"));
                let idle_ping = msg.to_lowercase().contains("waiting for your input");
                if !(idle_ping && matches!(s.status, Status::Done | Status::Idle)) {
                    s.status = Status::NeedsInput;
                    s.unseen = true;
                    s.notice = Some(shorten(&msg, 200));
                }
            }
            "Stop" => {
                s.status = Status::Done;
                s.unseen = true;
                s.activity = None;
                s.notice = None;
                if let Some(t) = s.turn_started_at.take() {
                    s.last_turn_ms = Some(now_ms() - t);
                }
                if let Some(m) = str_field(p, "last_assistant_message") {
                    s.last_message = Some(shorten(&m, 400));
                }
            }
            _ => {}
        }
    });
    let Some(info) = updated else { return };
    state.notify();

    let cfg = state.config.lock().unwrap().clone();
    let label = format!("#{} {}", info.slot, info.name);
    match ev {
        "SessionStart" => {
            if let Some(prompt) = take_pending(state, sid) {
                let st = state.clone();
                let sid = sid.to_string();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1200));
                    let _ = send_prompt(&st, &sid, &prompt);
                });
            }
        }
        "Notification" if info.status == Status::NeedsInput => {
            let msg = info.notice.clone().unwrap_or_default();
            push_chat(state, sid, "system", msg.clone());
            state.say(tr!("hook.say_waiting", label = label, msg = msg), "attention", Some(info.id.clone()));
            notify::send(&tr!("hook.notify_waiting", label = label), &msg, sid, cfg.sound, cfg.notify);
        }
        "Stop" => {
            let st = state.clone();
            let id = info.id.clone();
            let path = info.transcript_path.clone();
            let full = str_field(p, "last_assistant_message");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(350));
                let tail = path.as_deref().map(read_tail).unwrap_or_default();
                follow_transcript(&st, &id);
                if !last_is_assistant(&st, &id) {
                    if let Some(text) = full.clone().or_else(|| tail.last_text.clone()) {
                        push_chat(&st, &id, "assistant", text);
                    }
                }
                let info = st
                    .update(&id, |s| {
                        if let Some(t) = &tail.last_text {
                            s.last_message = Some(shorten(t, 400));
                        }
                        if tail.context_tokens.is_some() {
                            s.context_tokens = tail.context_tokens;
                        }
                        if tail.title.is_some() {
                            s.title = tail.title.clone();
                        }
                    })
                    .unwrap_or(info);
                let snippet = info.last_message.as_deref().map(|m| shorten(m, 140)).unwrap_or_default();
                st.say(tr!("hook.say_done", label = label), "done", Some(id.clone()));
                notify::send(&tr!("hook.notify_done", label = label), &snippet, &id, cfg.sound, cfg.notify);
            });
        }
        _ => {}
    }
}

fn detect_prompt(text: &str) -> Option<String> {
    let t = text.to_lowercase();
    if t.contains("do you trust") || t.contains("trust the files") || t.contains("trust this folder") {
        return Some(tr!("hook.trust"));
    }
    if t.contains("esc to cancel") || t.contains("enter to confirm") || t.contains("do you want to proceed") {
        return Some(tr!("hook.terminal_prompt"));
    }
    None
}

fn check_screens(state: &Arc<AppState>) -> bool {
    let mut changed = false;
    let candidates: Vec<_> = state
        .list()
        .into_iter()
        .filter(|s| s.screen_prompt || matches!(s.status, Status::Starting | Status::Working))
        .filter(|s| s.screen_prompt || crate::ask::pending(state, &s.id).is_none())
        .collect();
    for s in candidates {
        let text = screen_text(state, &s.id).unwrap_or_default();
        let detected = detect_prompt(&text).or_else(|| {
            (s.status == Status::Starting && now_ms() - s.started_at > START_TIMEOUT_MS)
                .then(|| tr!("hook.not_ready"))
        });
        if crate::ask::is_trust_dialog(&text) && !crate::ask::native_terminal(state) {
            crate::ask::push_trust(state, &s.id, &s.cwd);
        } else {
            crate::ask::drop_trust(state, &s.id);
        }
        match (detected, s.screen_prompt) {
            (Some(msg), false) => {
                state.update(&s.id, |x| {
                    x.prev_status = Some(x.status);
                    x.status = Status::NeedsInput;
                    x.screen_prompt = true;
                    x.unseen = true;
                    x.notice = Some(msg.to_string());
                });
                let label = format!("#{} {}", s.slot, s.name);
                push_chat(state, &s.id, "system", msg.to_string());
                state.say(tr!("hook.say_waiting", label = label, msg = msg), "attention", Some(s.id.clone()));
                let cfg = state.config.lock().unwrap().clone();
                notify::send(&tr!("hook.notify_waiting", label = label), &msg, &s.id, cfg.sound, cfg.notify);
                changed = true;
            }
            (Some(msg), true) if s.notice.as_deref() != Some(msg.as_str()) => {
                state.update(&s.id, |x| x.notice = Some(msg.to_string()));
                changed = true;
            }
            (None, true) => {
                state.update(&s.id, |x| {
                    x.status = x.prev_status.take().unwrap_or(Status::Idle);
                    x.screen_prompt = false;
                    x.unseen = false;
                    x.notice = None;
                });
                changed = true;
            }
            _ => {}
        }
    }
    changed
}

fn check_transcripts(state: &AppState) -> bool {
    let mut changed = false;
    for s in state.list().into_iter().filter(|s| s.status == Status::Working) {
        let Some(path) = s.transcript_path else { continue };
        let tail = read_tail(&path);
        state.update(&s.id, |x| {
            if tail.context_tokens.is_some() && tail.context_tokens != x.context_tokens {
                x.context_tokens = tail.context_tokens;
                changed = true;
            }
            if tail.title.is_some() && x.title.is_none() {
                x.title = tail.title.clone();
                changed = true;
            }
            if tail.interrupted && x.status == Status::Working {
                x.status = Status::Idle;
                x.activity = None;
                x.notice = Some(tr!("hook.interrupted"));
                x.turn_started_at = None;
                changed = true;
            }
        });
    }
    changed
}

pub fn start_watcher(state: Arc<AppState>) {
    std::thread::spawn(move || {
        let mut tick: u64 = 0;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            tick += 1;
            let mut changed = check_screens(&state);
            for s in state.list() {
                if s.transcript_path.is_some() {
                    follow_transcript(&state, &s.id);
                }
            }
            if tick % 3 == 0 {
                changed |= check_transcripts(&state);
                state.persist_sessions();
            }
            if tick % 20 == 1 {
                let report = state.scanner.lock().unwrap().scan();
                *state.usage.lock().unwrap() = Some(report);
                changed = true;
            }
            if changed {
                state.notify();
            }
        }
    });
}

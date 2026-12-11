use crate::config::Config;
use crate::feed::{finish, parse_line, Event, ToolCall};
use crate::usage::{UsageReport, UsageScanner};
use serde::{Deserialize, Serialize};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const CHAT_LIMIT: usize = 220;
const SCROLLBACK: usize = 3000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Starting,
    Idle,
    Working,
    NeedsInput,
    Done,
    Exited,
}

impl Status {
    pub fn label(self) -> String {
        crate::i18n::t(match self {
            Status::Starting => "status.starting",
            Status::Idle => "status.idle",
            Status::Working => "status.working",
            Status::NeedsInput => "status.needs_input",
            Status::Done => "status.done",
            Status::Exited => "status.exited",
        })
    }
}

#[derive(Clone)]
pub struct SessionInfo {
    pub id: String,
    pub slot: usize,
    pub name: String,
    pub cwd: String,
    pub status: Status,
    pub unseen: bool,
    pub title: Option<String>,
    pub last_prompt: Option<String>,
    pub last_message: Option<String>,
    pub activity: Option<String>,
    pub notice: Option<String>,
    pub context_tokens: Option<u64>,
    pub context_pct: Option<u8>,
    pub tool_count: u32,
    pub claude_session_id: Option<String>,
    pub transcript_path: Option<String>,
    pub started_at: i64,
    pub turn_started_at: Option<i64>,
    pub last_turn_ms: Option<i64>,
    pub screen_prompt: bool,
    pub skill: Option<String>,
    pub todo: Option<String>,
    pub prev_status: Option<Status>,
}

impl SessionInfo {
    pub fn alert(&self) -> bool {
        self.unseen && matches!(self.status, Status::Done | Status::NeedsInput)
    }

    pub fn detail(&self) -> String {
        match self.status {
            Status::Working => self.activity.clone().unwrap_or_else(|| tr!("detail.thinking")),
            Status::NeedsInput => self.notice.clone().unwrap_or_else(|| tr!("detail.waiting")),
            Status::Exited => self.notice.clone().unwrap_or_else(|| tr!("detail.exited")),
            Status::Starting => tr!("detail.starting"),
            _ => self
                .last_message
                .clone()
                .or_else(|| self.last_prompt.clone())
                .unwrap_or_else(|| tr!("detail.ready")),
        }
    }
}

#[derive(Clone)]
pub struct ChatMsg {
    pub role: &'static str,
    pub text: String,
    pub ts: i64,
    pub tool: Option<ToolCall>,
}

pub struct Session {
    pub info: SessionInfo,
    pub chat: Vec<ChatMsg>,
    pub chat_rev: u64,
    pub pending_prompt: Option<String>,
    follow_path: Option<String>,
    follow_offset: u64,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    pub screen: Arc<Mutex<vt100::Parser>>,
}

#[derive(Clone)]
pub struct Say {
    pub text: String,
    pub kind: &'static str,
    pub id: Option<String>,
    pub at: Instant,
}

type Waker = Box<dyn Fn() + Send + Sync>;

pub struct AppState {
    pub sessions: Mutex<Vec<Session>>,
    pub config: Mutex<Config>,
    pub config_path: PathBuf,
    pub project_path: PathBuf,
    pub settings_path: PathBuf,
    pub hook_port: AtomicU16,
    pub hook_token: String,
    pub scanner: Mutex<UsageScanner>,
    pub usage: Mutex<Option<UsageReport>>,
    pub say: Mutex<Option<Say>>,
    pub plan: Mutex<Option<crate::plan::PlanUsage>>,
    pub sessions_path: PathBuf,
    pub asks: Mutex<Vec<crate::ask::Ask>>,
    pub ask_seq: AtomicU64,
    saved: Mutex<String>,
    waker: Mutex<Option<Waker>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedSession {
    pub name: String,
    pub cwd: String,
    #[serde(default)]
    pub claude_session_id: Option<String>,
    #[serde(default)]
    pub transcript_path: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn app_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_default().join("Library/Application Support/dev.mikuagent.desktop")
}

impl AppState {
    pub fn new() -> Arc<Self> {
        let dir = app_dir();
        let config_path = dir.join("config.json");
        Arc::new(Self {
            config: Mutex::new(Config::load(&config_path, &dir.join(crate::config::PROJECT_FILE))),
            config_path,
            project_path: dir.join(crate::config::PROJECT_FILE),
            settings_path: dir.join("hooks-settings.json"),
            sessions: Mutex::new(Vec::new()),
            hook_port: AtomicU16::new(0),
            hook_token: uuid::Uuid::new_v4().simple().to_string(),
            scanner: Mutex::new(UsageScanner::default()),
            usage: Mutex::new(None),
            say: Mutex::new(None),
            plan: Mutex::new(crate::plan::load(&dir)),
            sessions_path: dir.join("sessions.json"),
            asks: Mutex::new(Vec::new()),
            ask_seq: AtomicU64::new(0),
            saved: Mutex::new(String::new()),
            waker: Mutex::new(None),
        })
    }

    pub fn set_waker(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.waker.lock().unwrap() = Some(Box::new(f));
    }

    pub fn notify(&self) {
        if let Some(w) = self.waker.lock().unwrap().as_ref() {
            w();
        }
    }

    pub fn say(&self, text: impl Into<String>, kind: &'static str, id: Option<String>) {
        *self.say.lock().unwrap() = Some(Say { text: text.into(), kind, id, at: Instant::now() });
        self.notify();
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let mut v: Vec<SessionInfo> = self.sessions.lock().unwrap().iter().map(|s| s.info.clone()).collect();
        v.sort_by_key(|s| s.slot);
        v
    }

    pub fn update<F: FnOnce(&mut SessionInfo)>(&self, id: &str, f: F) -> Option<SessionInfo> {
        let mut sessions = self.sessions.lock().unwrap();
        let s = sessions.iter_mut().find(|s| s.info.id == id)?;
        f(&mut s.info);
        Some(s.info.clone())
    }

    pub fn persist_sessions(&self) {
        let list: Vec<SavedSession> = self
            .list()
            .into_iter()
            .map(|s| SavedSession { name: s.name, cwd: s.cwd, claude_session_id: s.claude_session_id, transcript_path: s.transcript_path, title: s.title })
            .collect();
        let Ok(body) = serde_json::to_string_pretty(&list) else { return };
        let mut saved = self.saved.lock().unwrap();
        if *saved == body {
            return;
        }
        if let Some(dir) = self.sessions_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.sessions_path.with_extension("json.tmp");
        if std::fs::write(&tmp, &body).is_ok() && std::fs::rename(&tmp, &self.sessions_path).is_ok() {
            *saved = body;
        }
    }

    pub fn load_saved_sessions(&self) -> Vec<SavedSession> {
        std::fs::read_to_string(&self.sessions_path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save_config(&self) {
        self.config.lock().unwrap().save(&self.config_path);
    }

    pub fn save_project(&self, p: crate::config::ProjectConfig) -> Result<(), String> {
        let p = p.normalized();
        p.save(&self.project_path)?;
        let mut c = self.config.lock().unwrap();
        c.project = p;
        c.first_run = false;
        drop(c);
        self.notify();
        Ok(())
    }

    pub fn update_project(&self, f: impl FnOnce(&mut crate::config::ProjectConfig)) -> Result<(), String> {
        let mut p = self.config.lock().unwrap().project.clone();
        f(&mut p);
        self.save_project(p)
    }

    pub fn chat(&self, id: &str) -> (u64, Vec<ChatMsg>) {
        let sessions = self.sessions.lock().unwrap();
        sessions.iter().find(|s| s.info.id == id).map(|s| (s.chat_rev, s.chat.clone())).unwrap_or_default()
    }

    pub fn chat_rev(&self, id: &str) -> u64 {
        let sessions = self.sessions.lock().unwrap();
        sessions.iter().find(|s| s.info.id == id).map(|s| s.chat_rev).unwrap_or(0)
    }

    pub fn screen(&self, id: &str) -> Option<Arc<Mutex<vt100::Parser>>> {
        let sessions = self.sessions.lock().unwrap();
        sessions.iter().find(|s| s.info.id == id).map(|s| s.screen.clone())
    }

    pub fn mark_seen(&self, id: &str) {
        let changed = self
            .update(id, |s| {
                if s.unseen && s.status == Status::Done {
                    s.status = Status::Idle;
                }
                s.unseen = false;
            })
            .is_some();
        if changed {
            self.notify();
        }
    }

    pub fn rename(&self, id: &str, name: &str) {
        if !name.trim().is_empty() {
            self.update(id, |s| s.name = name.trim().to_string());
            self.persist_sessions();
            self.notify();
        }
    }
}

pub fn spawn(state: &Arc<AppState>, cwd: String, name: Option<String>) -> Result<String, String> {
    spawn_with(state, cwd, name, None)
}

fn spawn_with(state: &Arc<AppState>, cwd: String, name: Option<String>, resume: Option<&SavedSession>) -> Result<String, String> {
    let cwd_path = Path::new(&cwd);
    if !cwd_path.is_dir() {
        return Err(tr!("session.dir_missing", path = cwd));
    }
    let slot = {
        let sessions = state.sessions.lock().unwrap();
        (1..).find(|i| !sessions.iter().any(|s| s.info.slot == *i)).unwrap_or(1)
    };
    let claude_cmd = state.config.lock().unwrap().project.claude_command.clone();
    let (rows, cols) = (34u16, 120u16);
    let pair = native_pty_system()
        .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
        .map_err(|e| e.to_string())?;

    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut script = format!("exec {claude_cmd} --settings {}", shell_quote(&state.settings_path.to_string_lossy()));
    if let Some(csid) = resume.and_then(|r| r.claude_session_id.as_deref()) {
        script.push_str(&format!(" --resume {}", shell_quote(csid)));
    }
    let mut cmd = CommandBuilder::new(&shell);
    cmd.args(["-l", "-i", "-c", &script]);
    cmd.cwd(&cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    if std::env::var("LANG").is_err() {
        cmd.env("LANG", "en_US.UTF-8");
    }
    cmd.env_remove("CLAUDECODE");
    cmd.env_remove("CLAUDE_CODE_ENTRYPOINT");
    cmd.env("MIKU_AGENT_SID", &id);
    cmd.env("MIKU_AGENT_PORT", state.hook_port.load(Ordering::SeqCst).to_string());
    cmd.env("MIKU_AGENT_TOKEN", &state.hook_token);

    let mut child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let killer = child.clone_killer();
    let screen = Arc::new(Mutex::new(vt100::Parser::new(rows, cols, SCROLLBACK)));

    let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
        cwd_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| cwd.clone())
    });
    let info = SessionInfo {
        id: id.clone(),
        slot,
        name,
        cwd: cwd.clone(),
        status: Status::Starting,
        unseen: false,
        title: resume.and_then(|r| r.title.clone()),
        last_prompt: None,
        last_message: None,
        activity: Some(tr!("detail.starting")),
        notice: None,
        context_tokens: None,
        context_pct: None,
        tool_count: 0,
        claude_session_id: resume.and_then(|r| r.claude_session_id.clone()),
        transcript_path: resume.and_then(|r| r.transcript_path.clone()).filter(|p| Path::new(p).is_file()),
        started_at: now_ms(),
        turn_started_at: None,
        last_turn_ms: None,
        screen_prompt: false,
        skill: None,
        todo: None,
        prev_status: None,
    };
    state.sessions.lock().unwrap().push(Session {
        info,
        chat: Vec::new(),
        chat_rev: 0,
        pending_prompt: None,
        follow_path: None,
        follow_offset: 0,
        writer,
        master: pair.master,
        killer,
        screen: screen.clone(),
    });
    state.config.lock().unwrap().push_recent_dir(&cwd);
    state.save_config();
    state.persist_sessions();

    let st = state.clone();
    let id_r = id.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let reply = {
                        let mut p = screen.lock().unwrap();
                        p.process(&buf[..n]);
                        crate::term::replies(&buf[..n], p.screen())
                    };
                    if !reply.is_empty() {
                        let _ = write(&st, &id_r, &reply);
                    }
                    st.notify();
                }
            }
        }
    });

    let st = state.clone();
    let id_w = id.clone();
    std::thread::spawn(move || {
        let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
        st.update(&id_w, |s| {
            s.status = Status::Exited;
            s.activity = None;
            s.notice = Some(tr!("session.exited_code", code = code));
        });
        push_chat(&st, &id_w, "system", tr!("session.exited_code", code = code));
        crate::ask::drop_for(&st, &id_w);
        st.notify();
    });

    state.notify();
    Ok(id)
}

pub fn write(state: &AppState, id: &str, data: &[u8]) -> Result<(), String> {
    let mut sessions = state.sessions.lock().unwrap();
    let s = sessions.iter_mut().find(|s| s.info.id == id).ok_or("session not found")?;
    s.writer.write_all(data).map_err(|e| e.to_string())?;
    s.writer.flush().map_err(|e| e.to_string())
}

pub fn resize(state: &AppState, id: &str, cols: u16, rows: u16) {
    let sessions = state.sessions.lock().unwrap();
    if let Some(s) = sessions.iter().find(|s| s.info.id == id) {
        let (rows, cols) = (rows.max(4), cols.max(20));
        s.screen.lock().unwrap().screen_mut().set_size(rows, cols);
        let _ = s.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
    }
}

pub fn screen_text(state: &AppState, id: &str) -> Option<String> {
    let screen = state.screen(id)?;
    let text = screen.lock().unwrap().screen().contents();
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let end = lines.iter().rposition(|l| !l.is_empty()).map(|i| i + 1).unwrap_or(0);
    Some(lines[..end].join("\n"))
}

pub fn close(state: &AppState, id: &str) {
    let removed = {
        let mut sessions = state.sessions.lock().unwrap();
        sessions.iter().position(|s| s.info.id == id).map(|i| sessions.remove(i))
    };
    if let Some(mut s) = removed {
        let _ = s.killer.kill();
    }
    state.persist_sessions();
    state.notify();
}

pub fn restore(state: &Arc<AppState>) {
    for saved in state.load_saved_sessions() {
        let resume = saved.claude_session_id.is_some().then_some(&saved);
        if let Err(e) = spawn_with(state, saved.cwd.clone(), Some(saved.name.clone()), resume) {
            eprintln!("cannot restore session {}: {e}", saved.name);
        }
    }
    state.persist_sessions();
}

pub fn kill_all(state: &AppState) {
    for s in state.sessions.lock().unwrap().iter_mut() {
        let _ = s.killer.kill();
    }
}

fn trim_chat(s: &mut Session) {
    if s.chat.len() > CHAT_LIMIT {
        let cut = s.chat.len() - CHAT_LIMIT;
        s.chat.drain(..cut);
    }
    s.chat_rev += 1;
}

pub fn push_chat(state: &AppState, id: &str, role: &'static str, text: String) {
    let mut sessions = state.sessions.lock().unwrap();
    let Some(s) = sessions.iter_mut().find(|s| s.info.id == id) else { return };
    if s.chat.last().map(|m| m.role == role && m.text == text).unwrap_or(false) {
        return;
    }
    s.chat.push(ChatMsg { role, text, ts: now_ms(), tool: None });
    trim_chat(s);
    drop(sessions);
    state.notify();
}

pub fn last_is_assistant(state: &AppState, id: &str) -> bool {
    let sessions = state.sessions.lock().unwrap();
    sessions
        .iter()
        .find(|s| s.info.id == id)
        .and_then(|s| s.chat.iter().rev().find(|m| m.role == "user" || m.role == "assistant"))
        .map(|m| m.role == "assistant")
        .unwrap_or(false)
}

pub fn send_prompt(state: &Arc<AppState>, id: &str, text: &str) -> Result<(), String> {
    let status = {
        let mut sessions = state.sessions.lock().unwrap();
        let s = sessions.iter_mut().find(|s| s.info.id == id).ok_or("session not found")?;
        if s.info.status == Status::Starting {
            s.pending_prompt = Some(text.to_string());
        }
        s.info.status
    };
    match status {
        Status::Exited => Err(tr!("session.exited")),
        Status::Starting => Ok(()),
        _ => {
            write(state, id, format!("\x1b[200~{text}\x1b[201~").as_bytes())?;
            let st = state.clone();
            let id = id.to_string();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(150));
                let _ = write(&st, &id, b"\r");
            });
            Ok(())
        }
    }
}

pub fn take_pending(state: &AppState, id: &str) -> Option<String> {
    let mut sessions = state.sessions.lock().unwrap();
    sessions.iter_mut().find(|s| s.info.id == id).and_then(|s| s.pending_prompt.take())
}

pub fn follow_transcript(state: &AppState, id: &str) {
    let (path, offset) = {
        let mut sessions = state.sessions.lock().unwrap();
        let Some(s) = sessions.iter_mut().find(|s| s.info.id == id) else { return };
        let Some(path) = s.info.transcript_path.clone() else { return };
        if s.follow_path.as_deref() != Some(path.as_str()) {
            s.follow_path = Some(path.clone());
            s.follow_offset = 0;
        }
        (path, s.follow_offset)
    };
    let Ok(mut f) = std::fs::File::open(&path) else { return };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len <= offset || f.seek(SeekFrom::Start(offset)).is_err() {
        return;
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return;
    }
    let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else { return };
    let chunk = &buf[..=last_nl];
    let events: Vec<Event> = chunk.split(|&b| b == b'\n').filter(|l| !l.is_empty()).flat_map(parse_line).collect();

    let mut sessions = state.sessions.lock().unwrap();
    let Some(s) = sessions.iter_mut().find(|s| s.info.id == id) else { return };
    if s.follow_path.as_deref() != Some(path.as_str()) || s.follow_offset != offset {
        return;
    }
    s.follow_offset = offset + chunk.len() as u64;
    if events.is_empty() {
        return;
    }
    for e in events {
        match e {
            Event::User { text, ts } => s.chat.push(ChatMsg { role: "user", text, ts, tool: None }),
            Event::Assistant { text, ts } => s.chat.push(ChatMsg { role: "assistant", text, ts, tool: None }),
            Event::System { text, ts } => s.chat.push(ChatMsg { role: "system", text, ts, tool: None }),
            Event::Tool { call, ts } => s.chat.push(ChatMsg { role: "tool", text: String::new(), ts, tool: Some(call) }),
            Event::ToolResult { id: tid, is_error, text } => {
                if let Some(call) = s.chat.iter_mut().rev().filter_map(|m| m.tool.as_mut()).find(|c| c.id == tid) {
                    finish(call, is_error, &text);
                }
            }
        }
    }
    trim_chat(s);
    drop(sessions);
    state.notify();
}

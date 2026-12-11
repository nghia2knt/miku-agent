use chrono::TimeZone;
use crate::sessions::{self, AppState, ChatMsg, SessionInfo, Status};
use crate::term::TermView;
use crate::transcript::shorten;
use eframe::egui::{
    self, text::LayoutJob, Align, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Modifiers, Pos2, Rect, RichText,
    Sense, Stroke, TextFormat, TextureHandle, Vec2, ViewportCommand,
};
use crate::theme;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;


pub const AVATAR_WINDOW: &str = "Ani";
pub const COMPACT: Vec2 = Vec2::new(450.0, 250.0);
pub const EXPANDED: Vec2 = Vec2::new(600.0, 700.0);
const KEYS: [(&str, &str); 7] = [("1", "1"), ("2", "2"), ("3", "3"), ("↑", "\x1b[A"), ("↓", "\x1b[B"), ("Enter", "\r"), ("Esc", "\x1b")];

#[derive(Clone)]
pub enum Cmd {
    ToggleChat,
    OpenPanel,
    NewSession,
    Quit,
    ChangeAvatar,
    ResetAvatar,
    Scale(f32),
    Recenter,
    Sound,
    Notify,
    OpenSession(String),
    OpenSettings,
}

pub type CmdQueue = Arc<Mutex<Vec<Cmd>>>;

enum SessAction {
    OpenChat,
    OpenPanel,
    Stop,
    Rename(String),
    Reveal,
    CopyPath,
    VsCode,
    Close,
}

#[derive(Clone)]
struct PickItem {
    label: String,
    sub: String,
    path: Option<String>,
    other: bool,
}

pub struct MikuApp {
    pub state: Arc<AppState>,
    pub cmds: CmdQueue,
    avatar: Option<TextureHandle>,
    chat_open: bool,
    chat_id: Option<String>,
    chat_cache: (String, u64, Vec<ChatMsg>),
    open_tools: HashSet<String>,
    input: String,
    picker_open: bool,
    picker_group: String,
    picker_filter: String,
    picker_sel: usize,
    picker_stage: u8,
    pending: Option<String>,
    projects: Vec<(String, String, String, Color32, Vec<(String, String)>)>,
    screen_forced: bool,
    help: bool,
    error: Option<(String, Instant)>,
    close_armed: Option<Instant>,
    hist: Option<usize>,
    panel_open: bool,
    panel_id: Option<String>,
    term: TermView,
    chat_term: TermView,
    positioned: bool,
    last_saved: Instant,
    pub tray_title: Option<String>,
    focus_input: bool,
    menu_rename: Option<(String, String)>,
    menu_confirm: Option<String>,
    menu_action: Option<(String, SessAction)>,
    bubble: (String, f64, String),
    panel_settings: bool,
    settings: crate::settings::SettingsUi,
    open_link: Option<crate::links::Target>,
    theme_gen: u64,
    ask_drafts: std::collections::HashMap<u64, crate::ask::Draft>,
    ask_seen: u64,
    ask_since: std::collections::HashMap<u64, Instant>,
    ask_feedback: std::collections::HashMap<u64, String>,
    ask_watch: Instant,
}

fn status_color(s: &SessionInfo) -> Color32 {
    match s.status {
        Status::Starting | Status::Exited => theme::muted(),
        Status::Idle => theme::accent(),
        Status::Done if s.unseen => theme::alert(),
        Status::Done => theme::accent(),
        Status::Working => theme::working(),
        Status::NeedsInput => theme::waiting(),
    }
}

fn ctx_color(pct: u8) -> Color32 {
    match pct {
        0..=49 => theme::done(),
        50..=64 => theme::waiting(),
        65..=79 => Color32::from_rgb(255, 135, 0),
        _ => theme::alert(),
    }
}

fn ctx_meter(ui: &mut egui::Ui, pct: u8, size: f32) {
    let filled = (pct as usize / 10).min(10);
    let skull = if pct >= 80 { "💀 " } else { "" };
    let text = format!("{skull}{}{} {pct}%", "█".repeat(filled), "░".repeat(10 - filled));
    ui.label(RichText::new(text).font(FontId::monospace(size)).color(ctx_color(pct))).on_hover_text(tr!("chat.ctx_tip"));
}

fn fmt_num(n: u64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.2}M", n as f64 / 1e6),
        n if n >= 10_000 => format!("{}k", n / 1000),
        n if n >= 1000 => format!("{:.1}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

fn fmt_dur(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{}h{:02}m", s / 3600, (s / 60) % 60)
    }
}

fn hm(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

fn home(p: &str) -> String {
    match dirs::home_dir() {
        Some(h) => p.replacen(&*h.to_string_lossy(), "~", 1),
        None => p.to_string(),
    }
}

fn load_texture(ctx: &egui::Context, bytes: &[u8]) -> Option<TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("avatar", color, egui::TextureOptions::LINEAR))
}

fn inline_job(text: &str, size: f32, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let normal = TextFormat { font_id: FontId::proportional(size), color, ..Default::default() };
    let code = TextFormat {
        font_id: FontId::monospace(size - 1.0),
        color: Color32::from_rgb(240, 200, 150),
        background: Color32::from_white_alpha(14),
        ..Default::default()
    };
    let bold = TextFormat { font_id: FontId::proportional(size), color: Color32::WHITE, ..Default::default() };
    let mut rest = text;
    while !rest.is_empty() {
        let next_code = rest.find('`');
        let next_bold = rest.find("**");
        match (next_code, next_bold) {
            (Some(c), b) if b.map(|b| c < b).unwrap_or(true) => {
                job.append(&rest[..c], 0.0, normal.clone());
                let after = &rest[c + 1..];
                match after.find('`') {
                    Some(e) => {
                        job.append(&after[..e], 0.0, code.clone());
                        rest = &after[e + 1..];
                    }
                    None => {
                        job.append(&rest[c..], 0.0, normal.clone());
                        rest = "";
                    }
                }
            }
            (_, Some(b)) => {
                job.append(&rest[..b], 0.0, normal.clone());
                let after = &rest[b + 2..];
                match after.find("**") {
                    Some(e) => {
                        job.append(&after[..e], 0.0, bold.clone());
                        rest = &after[e + 2..];
                    }
                    None => {
                        job.append(&rest[b..], 0.0, normal.clone());
                        rest = "";
                    }
                }
            }
            _ => {
                job.append(rest, 0.0, normal.clone());
                rest = "";
            }
        }
    }
    job
}

fn option_row(ui: &mut egui::Ui, salt: (u64, usize, usize), multi: bool, on: bool, cur: bool, label: &str, desc: &str) -> egui::Response {
    let fill = match (on, cur) {
        (true, _) => theme::accent().gamma_multiply(0.18),
        (false, true) => Color32::from_white_alpha(16),
        _ => Color32::from_white_alpha(6),
    };
    let stroke = match (on, cur) {
        (_, true) => Stroke::new(2.0, theme::accent()),
        (true, false) => Stroke::new(1.0, theme::accent().gamma_multiply(0.7)),
        _ => Stroke::new(1.0, theme::muted().gamma_multiply(0.35)),
    };
    let inner = Frame::new().fill(fill).stroke(stroke).corner_radius(6).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let mark = match (multi, on) {
                (true, true) => "☑",
                (true, false) => "☐",
                (false, true) => "◉",
                (false, false) => "○",
            };
            ui.label(RichText::new(mark).size(14.0).color(if on { theme::accent() } else { theme::muted() }));
            ui.vertical(|ui| {
                ui.add(egui::Label::new(RichText::new(label).size(12.0).color(theme::text()).strong()).wrap().selectable(false));
                if !desc.is_empty() {
                    ui.add(egui::Label::new(RichText::new(desc).size(10.5).color(theme::muted())).wrap().selectable(false));
                }
            });
        });
    });
    ui.add_space(3.0);
    ui.interact(inner.response.rect, egui::Id::unique(("ask-opt", salt)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn code_block(ui: &mut egui::Ui, text: &str, color: Color32) {
    let frame = Frame::new()
        .fill(Color32::from_black_alpha(110))
        .corner_radius(5)
        .inner_margin(Margin { left: 7, right: 26, top: 5, bottom: 5 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::horizontal().id_salt(text.len() ^ text.as_ptr() as usize).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(text).font(FontId::monospace(10.5)).color(color)).extend());
            });
        });
    let rect = frame.response.rect;
    let id = egui::Id::unique(("code-copy", text));
    let now = ui.input(|i| i.time);
    let copied_at: Option<f64> = ui.data(|d| d.get_temp(id));
    let copied = copied_at.is_some_and(|t| now - t < 1.5);
    let hovered = ui.rect_contains_pointer(rect);
    let btn = Rect::from_min_size(Pos2::new(rect.max.x - 22.0, rect.min.y + 3.0), Vec2::splat(18.0));
    let r = ui.interact(btn, id.with("btn"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("term.copy"));
    let (icon, tint) = if copied {
        ("✔", theme::done())
    } else if r.hovered() {
        ("📋", theme::text())
    } else if hovered {
        ("📋", theme::muted())
    } else {
        ("📋", theme::muted().gamma_multiply(0.5))
    };
    let p = ui.painter();
    if r.hovered() || copied {
        p.rect_filled(btn, 4, Color32::from_white_alpha(18));
    }
    p.text(btn.center(), egui::Align2::CENTER_CENTER, icon, FontId::proportional(11.0), tint);
    if r.clicked() {
        ui.ctx().copy_text(text.to_string());
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    if copied {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
    }
}

fn linked_text(ui: &mut egui::Ui, text: &str, size: f32, color: Color32, cwd: &str, clicked: &mut Option<crate::links::Target>) {
    let links = crate::links::find(text, cwd);
    if links.is_empty() {
        ui.add(egui::Label::new(inline_job(text, size, color)).wrap());
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut pos = 0;
        for (r, target) in links {
            let (mut a, mut b) = (r.start, r.end);
            if text[..a].ends_with('`') && text[b..].starts_with('`') {
                a -= 1;
                b += 1;
            }
            if a < pos {
                continue;
            }
            if a > pos {
                ui.add(egui::Label::new(inline_job(&text[pos..a], size, color)).wrap());
            }
            let link = egui::Label::new(RichText::new(&text[r]).font(FontId::monospace(size - 1.0)).color(theme::link()).underline()).sense(Sense::click());
            let resp = ui.add(link).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{}\n{}", target.label(), tr!("link.tip")));
            if resp.clicked() {
                *clicked = Some(target);
            }
            pos = b;
        }
        if pos < text.len() {
            ui.add(egui::Label::new(inline_job(&text[pos..], size, color)).wrap());
        }
    });
}

fn markdown(ui: &mut egui::Ui, text: &str, cwd: &str, clicked: &mut Option<crate::links::Target>) {
    let mut in_code = false;
    let mut code = String::new();
    let mut para = String::new();
    let flush = |ui: &mut egui::Ui, para: &mut String, clicked: &mut Option<crate::links::Target>| {
        if !para.trim().is_empty() {
            linked_text(ui, para.trim_end(), 12.0, theme::text(), cwd, clicked);
        }
        para.clear();
    };
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            if in_code {
                code_block(ui, code.trim_end(), Color32::from_rgb(212, 221, 230));
                code.clear();
            } else {
                flush(ui, &mut para, clicked);
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        let t = line.trim_start();
        if t.starts_with('|') {
            flush(ui, &mut para, clicked);
            code_block(ui, line, theme::muted());
        } else if let Some(h) = t.strip_prefix("#").map(|h| h.trim_start_matches('#').trim()) {
            flush(ui, &mut para, clicked);
            ui.label(RichText::new(h).strong().color(Color32::WHITE).size(12.5));
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            flush(ui, &mut para, clicked);
            linked_text(ui, &format!("  • {item}"), 12.0, theme::text(), cwd, clicked);
        } else if t.is_empty() {
            flush(ui, &mut para, clicked);
        } else {
            para.push_str(line);
            para.push('\n');
        }
    }
    if in_code {
        code_block(ui, code.trim_end(), Color32::from_rgb(212, 221, 230));
    }
    flush(ui, &mut para, clicked);
}

impl MikuApp {
    pub fn new(state: Arc<AppState>, cmds: CmdQueue, ctx: &egui::Context) -> Self {
        let mut app = Self {
            state,
            cmds,
            avatar: None,
            chat_open: false,
            chat_id: None,
            chat_cache: (String::new(), u64::MAX, Vec::new()),
            open_tools: HashSet::new(),
            input: String::new(),
            picker_open: false,
            picker_group: "recent".into(),
            picker_filter: String::new(),
            picker_sel: 0,
            picker_stage: 0,
            pending: None,
            projects: Vec::new(),
            screen_forced: false,
            help: false,
            error: None,
            close_armed: None,
            menu_rename: None,
            menu_confirm: None,
            menu_action: None,
            bubble: (String::new(), 0.0, String::new()),
            panel_settings: false,
            settings: crate::settings::SettingsUi::new(),
            open_link: None,
            theme_gen: theme::generation(),
            ask_drafts: Default::default(),
            ask_seen: 0,
            ask_since: Default::default(),
            ask_feedback: Default::default(),
            ask_watch: Instant::now(),
            hist: None,
            panel_open: false,
            panel_id: None,
            term: TermView::new(),
            chat_term: TermView::new(),
            positioned: false,
            last_saved: Instant::now(),
            tray_title: None,
            focus_input: false,
        };
        app.reload_avatar(ctx);
        if app.state.config.lock().unwrap().first_run {
            app.open_settings(crate::settings::Tab::Projects);
        }
        let title = app.state.config.lock().unwrap().project.user_title.clone();
        app.state.say(crate::mood::address(&tr!("mood.greet"), &title), "info", None);
        app
    }

    fn reload_avatar(&mut self, ctx: &egui::Context) {
        let custom = self.state.config.lock().unwrap().project.avatar_image.clone();
        let bytes = Some(custom).filter(|p| !p.trim().is_empty()).and_then(|p| std::fs::read(crate::config::expand_home(&p)).ok());
        self.avatar = bytes
            .as_deref()
            .and_then(|b| load_texture(ctx, b))
            .or_else(|| load_texture(ctx, include_bytes!("../assets/miku.png")));
    }

    fn scale(&self) -> f32 {
        self.state.config.lock().unwrap().project.avatar_scale as f32
    }

    fn err(&mut self, msg: impl Into<String>) {
        self.error = Some((msg.into(), Instant::now()));
    }

    fn resize_window(&self, ctx: &egui::Context, size: Vec2) {
        let size = size * self.scale();
        let rect = ctx.input(|i| i.viewport().outer_rect);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if let Some(r) = rect {
            let pos = Pos2::new((r.max.x - size.x).max(0.0), (r.max.y - size.y).max(28.0));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        }
    }

    fn set_chat(&mut self, ctx: &egui::Context, open: bool) {
        if open != self.chat_open {
            self.chat_open = open;
            self.resize_window(ctx, if open { EXPANDED } else { COMPACT });
            if !open {
                self.picker_open = false;
                self.help = false;
            }
        }
        if open {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            crate::platform::activate();
            let list = self.state.list();
            if self.chat_id.as_ref().map(|id| !list.iter().any(|s| &s.id == id)).unwrap_or(true) {
                self.chat_id = list.iter().find(|s| s.alert()).or(list.first()).map(|s| s.id.clone());
            }
            if list.is_empty() && !self.picker_open {
                self.open_picker(None);
            }
            self.focus_input = true;
        }
    }

    fn select(&mut self, id: &str) {
        self.chat_id = Some(id.to_string());
        self.picker_open = false;
        self.pending = None;
        self.hist = None;
        self.focus_input = true;
    }

    fn open_picker(&mut self, text: Option<String>) {
        if text.is_some() {
            self.pending = text;
        }
        self.picker_open = true;
        self.picker_filter.clear();
        self.picker_sel = 0;
        self.projects = crate::projects::list(&self.state);
        let recent_empty = self.state.config.lock().unwrap().recent_dirs.is_empty();
        if self.picker_group == "recent" && recent_empty {
            self.picker_group = self.projects.first().map(|p| p.0.clone()).unwrap_or_else(|| "free".into());
        }
        self.picker_stage = 0;
        self.picker_sel = self.group_keys().iter().position(|k| *k == self.picker_group).unwrap_or(0);
        self.focus_input = true;
    }

    fn picker_items(&self) -> Vec<PickItem> {
        let q = self.picker_filter.trim().to_lowercase();
        let ok = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        match self.picker_group.as_str() {
            "recent" => self
                .state
                .config
                .lock()
                .unwrap()
                .recent_dirs
                .iter()
                .filter(|d| ok(d))
                .map(|d| PickItem {
                    label: d.rsplit('/').next().unwrap_or(d).to_string(),
                    sub: home(d),
                    path: Some(d.clone()),
                    other: false,
                })
                .collect(),
            "free" => {
                let sub = self.state.config.lock().unwrap().project.workspace.clone();
                let path = crate::projects::workspace(&self.state).ok();
                vec![
                    PickItem { label: tr!("picker.free_ws"), sub, path, other: false },
                    PickItem { label: tr!("picker.other"), sub: tr!("picker.other_sub"), path: None, other: true },
                ]
            }
            key => {
                let Some(g) = self.projects.iter().find(|g| g.0 == key) else { return vec![] };
                let mut v: Vec<PickItem> = g
                    .4
                    .iter()
                    .filter(|(n, _)| ok(n))
                    .map(|(n, p)| PickItem { label: n.clone(), sub: String::new(), path: Some(p.clone()), other: false })
                    .collect();
                if ok(&g.1) || ok(&tr!("picker.all_word")) {
                    v.push(PickItem { label: tr!("picker.whole", name = g.1), sub: home(&g.2), path: Some(g.2.clone()), other: false });
                }
                v
            }
        }
    }

    fn start_session(&mut self, cwd: String) {
        match sessions::spawn(&self.state, cwd, None) {
            Ok(id) => {
                if let Some(text) = self.pending.take() {
                    let _ = sessions::send_prompt(&self.state, &id, &text);
                    self.input.clear();
                }
                self.select(&id);
            }
            Err(e) => self.err(e),
        }
    }

    fn pick_other(&mut self) {
        let dir = rfd::FileDialog::new().set_title(tr!("picker.choose_dir")).pick_folder();
        crate::platform::activate();
        if let Some(d) = dir {
            self.start_session(d.to_string_lossy().to_string());
        }
    }

    fn send(&mut self) {
        let text = self.input.trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(id) = self.chat_id.clone().filter(|id| self.state.list().iter().any(|s| &s.id == id)) else {
            self.open_picker(Some(text));
            return;
        };
        match sessions::send_prompt(&self.state, &id, &text) {
            Ok(()) => {
                self.input.clear();
                self.hist = None;
            }
            Err(e) => self.err(e),
        }
    }

    fn send_key(&self, data: &str) {
        if let Some(id) = &self.chat_id {
            let _ = sessions::write(&self.state, id, data.as_bytes());
        }
    }

    fn open_settings(&mut self, tab: crate::settings::Tab) {
        self.panel_open = true;
        self.panel_settings = true;
        self.settings.tab = tab;
    }

    fn group_keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        if !self.state.config.lock().unwrap().recent_dirs.is_empty() {
            keys.push("recent".to_string());
        }
        keys.extend(self.projects.iter().map(|p| p.0.clone()));
        keys.push("free".into());
        keys
    }

    fn group_label(&self, key: &str) -> (String, String, Color32) {
        match key {
            "recent" => {
                let n = self.state.config.lock().unwrap().recent_dirs.len();
                (tr!("picker.recent"), tr!("picker.recent_sub", n = n), theme::text())
            }
            "free" => (tr!("picker.free"), tr!("picker.free_sub"), theme::accent()),
            "settings" => (tr!("picker.settings"), tr!("picker.settings_sub"), theme::muted()),
            k => match self.projects.iter().find(|g| g.0 == k) {
                Some(g) => (g.1.clone(), tr!("picker.group_sub", n = g.4.len(), path = home(&g.2)), g.3),
                None => (k.to_string(), String::new(), theme::text()),
            },
        }
    }

    fn picker_rows(&self) -> Vec<(String, String, Color32, Result<String, PickItem>)> {
        let q = self.picker_filter.trim().to_lowercase();
        if self.picker_stage == 1 {
            let color = self.group_label(&self.picker_group).2;
            return self.picker_items().into_iter().map(|it| (it.label.clone(), it.sub.clone(), color, Err(it))).collect();
        }
        if q.is_empty() {
            let mut keys = self.group_keys();
            keys.push("settings".into());
            return keys
                .into_iter()
                .map(|k| {
                    let (l, sub, c) = self.group_label(&k);
                    (l, sub, c, Ok(k))
                })
                .collect();
        }
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for g in &self.projects {
            for (n, p) in &g.4 {
                if n.to_lowercase().contains(&q) && seen.insert(p.clone()) {
                    let it = PickItem { label: n.clone(), sub: g.1.clone(), path: Some(p.clone()), other: false };
                    rows.push((n.clone(), g.1.clone(), g.3, Err(it)));
                }
            }
        }
        for d in self.state.config.lock().unwrap().recent_dirs.iter() {
            if d.to_lowercase().contains(&q) && seen.insert(d.clone()) {
                let name = d.rsplit('/').next().unwrap_or(d).to_string();
                let it = PickItem { label: name.clone(), sub: home(d), path: Some(d.clone()), other: false };
                rows.push((name, home(d), theme::text(), Err(it)));
            }
        }
        rows
    }

    fn picker_back(&mut self) {
        self.picker_stage = 0;
        self.picker_filter.clear();
        self.picker_sel = self.group_keys().iter().position(|k| *k == self.picker_group).unwrap_or(0);
        self.focus_input = true;
    }

    fn picker_activate(&mut self, row: Result<String, PickItem>) {
        match row {
            Ok(key) if key == "settings" => self.open_settings(crate::settings::Tab::Projects),
            Ok(key) => {
                self.picker_group = key;
                self.picker_stage = 1;
                self.picker_sel = 0;
                self.picker_filter.clear();
                self.focus_input = true;
            }
            Err(it) => {
                if it.other {
                    self.pick_other();
                } else if let Some(p) = it.path {
                    self.start_session(p);
                }
            }
        }
    }

    fn handle_cmds(&mut self, ctx: &egui::Context) {
        let cmds: Vec<Cmd> = std::mem::take(&mut *self.cmds.lock().unwrap());
        for c in cmds {
            match c {
                Cmd::ToggleChat => {
                    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
                    self.set_chat(ctx, !(self.chat_open && focused));
                }
                Cmd::OpenPanel => {
                    self.panel_open = !self.panel_open;
                    if self.panel_open {
                        crate::platform::activate();
                    }
                }
                Cmd::NewSession => {
                    self.set_chat(ctx, true);
                    self.open_picker(None);
                }
                Cmd::Quit => {
                    self.state.persist_sessions();
                    sessions::kill_all(&self.state);
                    self.state.save_config();
                    std::process::exit(0);
                }
                Cmd::ChangeAvatar => {
                    if let Some(p) = rfd::FileDialog::new().add_filter(tr!("dialog.image"), &["png", "jpg", "jpeg"]).pick_file() {
                        let path = crate::config::collapse_home(&p.to_string_lossy());
                        if let Err(e) = self.state.update_project(|c| c.avatar_image = path) {
                            self.err(e);
                        }
                        self.reload_avatar(ctx);
                    }
                }
                Cmd::ResetAvatar => {
                    if let Err(e) = self.state.update_project(|c| c.avatar_image.clear()) {
                        self.err(e);
                    }
                    self.reload_avatar(ctx);
                }
                Cmd::Scale(s) => {
                    if let Err(e) = self.state.update_project(|c| c.avatar_scale = s as f64) {
                        self.err(e);
                    }
                    let s = self.scale();
                    ctx.set_zoom_factor(s);
                    self.resize_window(ctx, if self.chat_open { EXPANDED } else { COMPACT });
                }
                Cmd::Recenter => {
                    if let Some(m) = ctx.input(|i| i.viewport().monitor_size) {
                        let size = if self.chat_open { EXPANDED } else { COMPACT } * self.scale();
                        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(Pos2::new(m.x - size.x - 24.0, m.y - size.y - 90.0)));
                    }
                }
                Cmd::OpenSettings => self.open_settings(crate::settings::Tab::Projects),
                Cmd::OpenSession(id) => {
                    if self.state.list().iter().any(|s| s.id == id) {
                        self.set_chat(ctx, true);
                        self.select(&id);
                        self.state.mark_seen(&id);
                    }
                }
                Cmd::Sound => {
                    let mut c = self.state.config.lock().unwrap();
                    c.sound = !c.sound;
                    drop(c);
                    self.state.save_config();
                }
                Cmd::Notify => {
                    let mut c = self.state.config.lock().unwrap();
                    c.notify = !c.notify;
                    drop(c);
                    self.state.save_config();
                }
            }
        }
    }

    fn handle_position(&mut self, ctx: &egui::Context) {
        let (rect, monitor) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().monitor_size));
        if !self.positioned {
            if let Some(m) = monitor {
                let (right, bottom) = {
                    let c = self.state.config.lock().unwrap();
                    (c.avatar_right.map(|v| v as f32), c.avatar_bottom.map(|v| v as f32))
                };
                let size = COMPACT * self.scale();
                let right = right.unwrap_or(m.x - 24.0).min(m.x);
                let bottom = bottom.unwrap_or(m.y - 90.0).min(m.y);
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(Pos2::new(right - size.x, (bottom - size.y).max(28.0))));
                self.positioned = true;
            }
            return;
        }
        if let Some(r) = rect {
            let mut c = self.state.config.lock().unwrap();
            let changed = c.avatar_right != Some(r.max.x as f64) || c.avatar_bottom != Some(r.max.y as f64);
            if changed {
                c.avatar_right = Some(r.max.x as f64);
                c.avatar_bottom = Some(r.max.y as f64);
                if self.last_saved.elapsed().as_secs() > 5 {
                    c.save(&self.state.config_path);
                    self.last_saved = Instant::now();
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if !self.chat_open {
            return;
        }
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let alt = Modifiers::ALT;
        let consume = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if self.help && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))) {
            self.help = false;
            return;
        }
        if consume(cmd, Key::Slash) {
            self.help = true;
        }
        let picker_shown = self.picker_open || self.state.list().is_empty();
        if picker_shown && self.picker_stage == 1 && consume(Modifiers::NONE, Key::Escape) {
            self.picker_back();
        }
        let term_owns_esc = !picker_shown && self.state.config.lock().unwrap().project.chat_terminal;
        if !term_owns_esc && consume(Modifiers::NONE, Key::Escape) {
            if self.picker_open && !self.state.list().is_empty() {
                self.picker_open = false;
                self.pending = None;
            } else if self.screen_forced {
                self.screen_forced = false;
            } else {
                self.set_chat(ctx, false);
            }
        }
        if consume(cmd, Key::N) {
            if self.picker_open && !self.state.list().is_empty() {
                self.picker_open = false;
            } else {
                let t = Some(self.input.trim().to_string()).filter(|t| !t.is_empty());
                self.open_picker(t);
            }
        }
        let list = self.state.list();
        for (n, k) in [(1, Key::Num1), (2, Key::Num2), (3, Key::Num3), (4, Key::Num4), (5, Key::Num5), (6, Key::Num6), (7, Key::Num7), (8, Key::Num8), (9, Key::Num9)] {
            if consume(cmd, k) {
                if let Some(s) = list.iter().find(|s| s.slot == n) {
                    self.select(&s.id.clone());
                }
            }
            if consume(alt, k) {
                self.send_key(&n.to_string());
            }
        }
        for (k, d) in [(Key::OpenBracket, -1i32), (Key::CloseBracket, 1)] {
            if consume(cmd, k) && !list.is_empty() {
                let i = list.iter().position(|s| Some(&s.id) == self.chat_id.as_ref()).unwrap_or(0) as i32;
                let id = list[((i + d).rem_euclid(list.len() as i32)) as usize].id.clone();
                self.select(&id);
            }
        }
        if consume(cmd, Key::Period) {
            self.send_key("\x1b");
        }
        if !self.picker_open {
            if consume(alt, Key::ArrowUp) {
                self.send_key("\x1b[A");
            }
            if consume(alt, Key::ArrowDown) {
                self.send_key("\x1b[B");
            }
            if consume(alt, Key::Enter) {
                self.send_key("\r");
            }
        }
        if consume(cmd, Key::T) {
            self.screen_forced = !self.screen_forced;
        }
        if consume(cmd, Key::E) {
            if let Some(t) = self.chat_cache.2.iter().rev().find_map(|m| m.tool.as_ref().filter(|t| t.kind != "todo")) {
                if !self.open_tools.remove(&t.id) {
                    self.open_tools.insert(t.id.clone());
                }
            }
        }
        if consume(cmd, Key::O) {
            self.panel_open = true;
            self.panel_id = self.chat_id.clone();
        }
        if consume(cmd_shift, Key::O) {
            self.pick_other();
        }
        if consume(cmd_shift, Key::W) {
            if let Some(s) = list.iter().find(|s| Some(&s.id) == self.chat_id.as_ref()) {
                if self.close_armed.map(|t| t.elapsed().as_millis() < 2500).unwrap_or(false) {
                    sessions::close(&self.state, &s.id);
                    self.close_armed = None;
                    self.error = None;
                } else {
                    self.close_armed = Some(Instant::now());
                    self.err(tr!("chat.close_confirm", slot = s.slot, name = s.name));
                }
            }
        }
    }

    /* ---------------- drawing: avatar + card ---------------- */
    fn session_menu(&mut self, r: &egui::Response, s: &SessionInfo) {
        let mut act = None;
        let shown = egui::Popup::context_menu(r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_min_width(210.0);
            ui.label(RichText::new(format!("#{} {}", s.slot, s.name)).strong().size(11.5).color(theme::accent()));
            ui.add(egui::Label::new(RichText::new(home(&s.cwd)).size(10.0).color(theme::dim())).truncate());
            ui.separator();
            if ui.button(tr!("menu.open_chat")).clicked() {
                act = Some(SessAction::OpenChat);
            }
            if ui.button(tr!("menu.open_panel")).clicked() {
                act = Some(SessAction::OpenPanel);
            }
            if ui.add_enabled(s.status == Status::Working, egui::Button::new(tr!("menu.stop"))).clicked() {
                act = Some(SessAction::Stop);
            }
            match &mut self.menu_rename {
                Some((id, buf)) if *id == s.id => {
                    let te = ui.add(egui::TextEdit::singleline(buf).hint_text(tr!("menu.rename_hint")).desired_width(f32::INFINITY));
                    if !te.has_focus() && !te.lost_focus() {
                        te.request_focus();
                    }
                    if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        act = Some(SessAction::Rename(buf.clone()));
                    }
                }
                _ => {
                    if ui.button(tr!("menu.rename")).clicked() {
                        self.menu_rename = Some((s.id.clone(), s.name.clone()));
                        self.menu_confirm = None;
                    }
                }
            }
            if ui.button(tr!("menu.reveal")).clicked() {
                act = Some(SessAction::Reveal);
            }
            if ui.button(tr!("menu.copy_path")).clicked() {
                act = Some(SessAction::CopyPath);
            }
            if ui.button(tr!("menu.vscode")).clicked() {
                act = Some(SessAction::VsCode);
            }
            ui.separator();
            let busy = matches!(s.status, Status::Working | Status::NeedsInput);
            let armed = self.menu_confirm.as_deref() == Some(s.id.as_str());
            let label = if armed { tr!("menu.close_armed") } else { tr!("menu.close") };
            if ui.button(RichText::new(label).color(theme::alert())).clicked() {
                if busy && !armed {
                    self.menu_confirm = Some(s.id.clone());
                } else {
                    act = Some(SessAction::Close);
                }
            }
            if act.is_some() {
                ui.close();
            }
        });
        if shown.is_none() {
            if self.menu_rename.as_ref().map(|(id, _)| *id == s.id).unwrap_or(false) {
                self.menu_rename = None;
            }
            if self.menu_confirm.as_deref() == Some(s.id.as_str()) {
                self.menu_confirm = None;
            }
        }
        if let Some(a) = act {
            self.menu_rename = None;
            self.menu_confirm = None;
            self.menu_action = Some((s.id.clone(), a));
        }
    }

    fn apply_menu_action(&mut self, ctx: &egui::Context) {
        let Some((id, act)) = self.menu_action.take() else { return };
        match act {
            SessAction::OpenChat => {
                self.set_chat(ctx, true);
                self.select(&id);
            }
            SessAction::OpenPanel => {
                self.panel_open = true;
                self.panel_id = Some(id.clone());
                self.state.mark_seen(&id);
            }
            SessAction::Stop => {
                let _ = sessions::write(&self.state, &id, b"\x1b");
            }
            SessAction::Rename(name) => self.state.rename(&id, &name),
            SessAction::Reveal => {
                if let Some(s) = self.state.list().into_iter().find(|s| s.id == id) {
                    if let Err(e) = std::process::Command::new("open").arg(&s.cwd).spawn() {
                        self.err(tr!("err.open_dir", e = e));
                    }
                }
            }
            SessAction::VsCode => {
                if let Some(s) = self.state.list().into_iter().find(|s| s.id == id) {
                    if let Err(e) = crate::links::open_folder(std::path::Path::new(&s.cwd)) {
                        self.err(tr!("err.vscode", e = e));
                    }
                }
            }
            SessAction::CopyPath => {
                if let Some(s) = self.state.list().into_iter().find(|s| s.id == id) {
                    ctx.copy_text(s.cwd);
                }
            }
            SessAction::Close => {
                sessions::close(&self.state, &id);
                if self.chat_id.as_deref() == Some(id.as_str()) {
                    self.chat_id = self.state.list().first().map(|s| s.id.clone());
                }
            }
        }
    }

    fn draw_bottom(&mut self, ui: &mut egui::Ui, list: &[SessionInfo]) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        let row = Rect::from_min_max(Pos2::new(full.min.x, full.max.y - 246.0), full.max);
        let fig = Rect::from_min_max(Pos2::new(row.max.x - 190.0, row.min.y), row.max);
        let card_rect = Rect::from_min_max(Pos2::new(fig.min.x - 254.0, row.min.y + 4.0), Pos2::new(fig.min.x - 2.0, row.max.y - 12.0));

        let alerts = list.iter().filter(|s| s.alert()).count();
        let working = list.iter().any(|s| s.status == Status::Working);
        let t = ctx.input(|i| i.time) as f32;
        let mut offset = 0.0;
        let mut angle = 0.0;
        if alerts > 0 {
            angle = (t * 7.0).sin() * 0.05 * ((t * 0.6).sin().max(0.0));
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        } else if working {
            offset = -((t * 5.5).sin().abs()) * 8.0;
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        let img_area = Rect::from_min_max(fig.min + Vec2::new(0.0, 6.0), fig.max - Vec2::new(0.0, 26.0));
        let mut head = Pos2::new(img_area.center().x, img_area.min.y + 70.0);
        if let Some(tex) = &self.avatar {
            let ts = tex.resolution_vec2();
            let s = (img_area.width() / ts.x).min(img_area.height() / ts.y);
            let size = ts * s;
            let r = Rect::from_min_size(Pos2::new(img_area.center().x - size.x / 2.0, img_area.max.y - size.y + offset), size);
            egui::Image::new(tex).rotate(angle, Vec2::splat(0.5)).paint_at(ui, r);
            head = Pos2::new(r.center().x, r.min.y - offset);
        }
        let resp = ui.interact(img_area, egui::Id::unique("figure"), Sense::click_and_drag());
        if resp.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        } else if resp.clicked() {
            if let Some(a) = list.iter().find(|s| s.alert()) {
                let id = a.id.clone();
                self.set_chat(&ctx, true);
                self.select(&id);
            } else {
                let open = !self.chat_open;
                self.set_chat(&ctx, open);
            }
        }
        self.draw_bubble(ui, list, fig, head);
        self.draw_plan(ui, fig);
        let p = ui.painter();
        if alerts > 0 {
            let all_amber = list.iter().filter(|s| s.alert()).all(|s| s.status == Status::NeedsInput);
            let c = Pos2::new(img_area.max.x - 34.0, img_area.min.y + 16.0);
            p.circle(c, 11.0, if all_amber { theme::waiting() } else { theme::alert() }, Stroke::new(2.0, Color32::WHITE));
            p.text(c, egui::Align2::CENTER_CENTER, alerts.to_string(), FontId::proportional(12.0), Color32::WHITE);
        }
        const MAX_CHIPS: usize = 6;
        let overflow = list.len() > MAX_CHIPS;
        let shown_n = if overflow { MAX_CHIPS - 1 } else { list.len() };
        let n = (shown_n + overflow as usize) as f32;
        if overflow {
            let c = Pos2::new(fig.center().x + (shown_n as f32 - (n - 1.0) / 2.0) * 26.0, fig.max.y - 13.0);
            let rest = &list[shown_n..];
            let color = if rest.iter().any(|s| s.alert()) { theme::alert() } else { theme::muted() };
            p.circle(c, 10.0, color, Stroke::new(2.0, Color32::WHITE));
            p.text(c, egui::Align2::CENTER_CENTER, format!("+{}", rest.len()), FontId::proportional(9.5), Color32::WHITE);
            let r = ui.interact(Rect::from_center_size(c, Vec2::splat(20.0)), egui::Id::unique("chip-more"), Sense::click());
            if r.clicked() {
                self.panel_open = true;
                self.panel_id = rest.iter().find(|s| s.alert()).or(rest.first()).map(|s| s.id.clone());
            }
            let tip: Vec<String> = rest.iter().map(|s| format!("#{} {} — {}", s.slot, s.name, s.status.label())).collect();
            r.on_hover_text(format!("{}\n{}", tip.join("\n"), tr!("chip.more_tip")));
        }
        for (i, s) in list.iter().take(shown_n).enumerate() {
            let c = Pos2::new(fig.center().x + (i as f32 - (n - 1.0) / 2.0) * 26.0, fig.max.y - 13.0);
            let sel = self.chat_open && Some(&s.id) == self.chat_id.as_ref();
            p.circle(c, 10.0, status_color(s), Stroke::new(2.0, if sel { theme::accent() } else { Color32::WHITE }));
            p.text(c, egui::Align2::CENTER_CENTER, s.slot.to_string(), FontId::proportional(10.5), Color32::WHITE);
            let r = ui.interact(Rect::from_center_size(c, Vec2::splat(20.0)), egui::Id::unique(("chip", i)), Sense::click());
            if r.clicked() {
                let id = s.id.clone();
                self.set_chat(&ctx, true);
                self.select(&id);
            }
            self.session_menu(&r, s);
            r.on_hover_text(tr!("chip.tip", slot = s.slot, name = s.name, status = s.status.label()));
        }

        let mut card = ui.new_child(egui::UiBuilder::new().max_rect(card_rect).layout(Layout::bottom_up(Align::Min)));
        Frame::new()
            .fill(theme::glass())
            .stroke(Stroke::new(1.0, theme::accent().gamma_multiply(0.3)))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(8, 6))
            .show(&mut card, |ui| {
                ui.set_width(card_rect.width() - 18.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| self.draw_card(ui, list));
            });
    }

    fn draw_bubble(&mut self, ui: &mut egui::Ui, list: &[SessionInfo], fig: Rect, head: Pos2) {
        use chrono::Timelike;
        let ctx = ui.ctx().clone();
        let t = ctx.input(|i| i.time);
        let title = self.state.config.lock().unwrap().project.user_title.clone();
        let line = crate::mood::compose(list, sessions::now_ms(), chrono::Local::now().hour(), &title);
        let key = format!("{:?}{:?}", line.mood, line.target);
        if line.text != self.bubble.0 {
            let start = if key == self.bubble.2 && !self.bubble.0.is_empty() { self.bubble.1.min(t - 10.0) } else { t };
            self.bubble = (line.text.clone(), start, key);
        }
        let age = (t - self.bubble.1) as f32;
        let total = line.text.chars().count();
        let typed = ((age * 45.0) as usize).min(total);
        if typed < total || age < 0.3 {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs(5));
        }
        let accent = match line.mood {
            crate::mood::Mood::Busy => theme::working(),
            crate::mood::Mood::Waiting => theme::waiting(),
            crate::mood::Mood::Happy => theme::done(),
            crate::mood::Mood::Sleepy => theme::special(),
            crate::mood::Mood::Chill => theme::accent(),
        };

        let top = fig.min.y + 2.0;
        let bottom = (head.y - 8.0).max(top + 26.0);
        let max_w = fig.width() - 8.0;
        let pad = Vec2::new(8.0, 5.0);
        let font = FontId::proportional(10.5);
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        let rows = (((bottom - top - pad.y * 2.0) / row_h).floor() as usize).clamp(1, 4);
        let layout = |text: String| {
            let mut job = LayoutJob::simple(text, font.clone(), theme::text(), max_w - pad.x * 2.0);
            job.wrap.max_rows = rows;
            ui.painter().layout_job(job)
        };
        let full = layout(line.text.clone());
        let shown = layout(line.text.chars().take(typed.max(1)).collect());
        let size = full.size() + pad * 2.0;
        let cx = head.x.clamp(fig.min.x + 4.0 + size.x / 2.0, fig.max.x - 4.0 - size.x / 2.0);
        let rect = Rect::from_min_size(Pos2::new(cx - size.x / 2.0, bottom - size.y), size);

        let alpha = (age / 0.3).clamp(0.0, 1.0);
        let mut p = ui.painter().clone();
        p.set_opacity(alpha);
        let lift = (1.0 - alpha) * 6.0;
        let rect = rect.translate(Vec2::new(0.0, lift));
        let tail_x = head.x.clamp(rect.min.x + 12.0, rect.max.x - 12.0);
        let stroke = Stroke::new(1.0, accent.gamma_multiply(0.7));
        p.rect(rect, 10, theme::glass(), stroke, egui::StrokeKind::Inside);
        p.add(egui::Shape::convex_polygon(
            vec![Pos2::new(tail_x - 6.0, rect.max.y - 1.0), Pos2::new(tail_x + 6.0, rect.max.y - 1.0), Pos2::new(tail_x, rect.max.y + 6.0)],
            theme::glass(),
            Stroke::NONE,
        ));
        p.line_segment([Pos2::new(tail_x - 6.0, rect.max.y), Pos2::new(tail_x, rect.max.y + 6.0)], stroke);
        p.line_segment([Pos2::new(tail_x, rect.max.y + 6.0), Pos2::new(tail_x + 6.0, rect.max.y)], stroke);
        p.circle_filled(rect.left_top() + Vec2::new(6.0, 6.0), 2.5, accent);
        p.galley(rect.min + pad, shown, theme::text());

        let r = ui.interact(rect, egui::Id::unique("mood-bubble"), Sense::click());
        if r.clicked() {
            self.set_chat(&ctx, true);
            if let Some(id) = &line.target {
                self.select(id);
            }
        }
        r.on_hover_text(&line.text);
    }

    fn draw_plan(&self, ui: &mut egui::Ui, fig: Rect) {
        let plan = self.state.plan.lock().unwrap().clone();
        let now = chrono::Local::now();
        let now_s = now.timestamp();
        let rows: [(&str, String, Option<crate::plan::Limit>); 2] = [
            ("5h", tr!("plan.five"), plan.as_ref().and_then(|p| p.five_hour)),
            ("7d", tr!("plan.seven"), plan.as_ref().and_then(|p| p.seven_day)),
        ];
        let rect = Rect::from_min_size(Pos2::new(fig.min.x + 2.0, fig.max.y - 30.0 - 34.0), Vec2::new(82.0, 34.0));
        let p = ui.painter();
        p.rect(rect, 7, theme::glass(), Stroke::new(1.0, theme::accent().gamma_multiply(0.3)), egui::StrokeKind::Inside);
        let mut tip = Vec::new();
        for (i, (short, long, lim)) in rows.iter().enumerate() {
            let y = rect.min.y + 9.0 + i as f32 * 15.0;
            let expired = lim.and_then(|l| l.resets_at).map(|r| r <= now_s).unwrap_or(false);
            let pct = lim.map(|l| if expired { 0.0 } else { l.pct }).unwrap_or(0.0) as f32;
            let color = match (lim.is_some(), pct) {
                (false, _) => theme::dim(),
                (_, x) if x >= 90.0 => theme::alert(),
                (_, x) if x >= 70.0 => theme::waiting(),
                _ => theme::accent(),
            };
            p.text(Pos2::new(rect.min.x + 6.0, y), egui::Align2::LEFT_CENTER, *short, FontId::proportional(9.0), theme::muted());
            let bar = Rect::from_min_size(Pos2::new(rect.min.x + 22.0, y - 2.0), Vec2::new(28.0, 4.0));
            p.rect_filled(bar, 2, Color32::from_white_alpha(28));
            if pct > 0.0 {
                p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * (pct / 100.0).min(1.0), bar.height())), 2, color);
            }
            let label = if lim.is_some() { format!("{:.0}%", pct) } else { "—".into() };
            p.text(Pos2::new(rect.max.x - 6.0, y), egui::Align2::RIGHT_CENTER, label, FontId::proportional(10.0).clone(), color);
            let line = match lim {
                Some(l) => {
                    let reset = l.resets_at.and_then(|r| chrono::Local.timestamp_opt(r, 0).single()).map(|r| {
                        let left = (r.timestamp() - now_s).max(0);
                        let when = if r.date_naive() == now.date_naive() { r.format("%H:%M").to_string() } else { r.format("%a %d/%m %H:%M").to_string() };
                        tr!("plan.reset_at", when = when, h = left / 3600, m = format!("{:02}", (left % 3600) / 60))
                    });
                    if expired { tr!("plan.was_reset", label = long) } else { format!("{long}: {:.0}%{}", l.pct, reset.unwrap_or_default()) }
                }
                None => tr!("plan.no_data", label = long),
            };
            tip.push(line);
        }
        match plan {
            Some(pl) => tip.push(tr!("plan.updated", ago = fmt_dur(sessions::now_ms() - pl.updated_at))),
            None => tip.push(tr!("plan.hint")),
        }
        ui.interact(rect, egui::Id::unique("plan-usage"), Sense::hover()).on_hover_text(tip.join("\n"));
    }

    fn draw_card(&mut self, ui: &mut egui::Ui, list: &[SessionInfo]) {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::i18n::avatar_name().to_uppercase()).strong().size(9.5).color(theme::accent()));
            if let Some(u) = self.state.usage.lock().unwrap().clone() {
                let total = |t: &crate::usage::Tokens| t.input + t.output + t.cache_write;
                let mut s = tr!("card.today", n = fmt_num(total(&u.today)));
                if let (Some(_), Some(end)) = (u.block_start, u.block_end) {
                    s += &format!(" · 5h {} ↺{}", fmt_num(total(&u.block)), hm(end));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(s).size(9.5).color(theme::muted())).on_hover_text(format!(
                        "in {} · out {} · cache+ {} · cache↺ {}\n{}",
                        fmt_num(u.today.input),
                        fmt_num(u.today.output),
                        fmt_num(u.today.cache_write),
                        fmt_num(u.today.cache_read),
                        tr!("card.usage_tip", msgs = u.today_messages, sessions = u.today_sessions, rate = fmt_num(u.burn_per_min))
                    ));
                });
            }
        });
        let say = self.state.say.lock().unwrap().clone();
        if let Some(say) = say.filter(|s| s.at.elapsed().as_secs() < 8) {
            let c = match say.kind {
                "done" => theme::alert(),
                "attention" => theme::waiting(),
                _ => theme::accent(),
            };
            let r = Frame::new()
                .fill(c.gamma_multiply(0.15))
                .corner_radius(5)
                .inner_margin(Margin::symmetric(6, 3))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(&say.text).size(10.5).color(theme::text())).wrap());
                })
                .response
                .interact(Sense::click());
            if r.clicked() {
                let ctx = ui.ctx().clone();
                self.set_chat(&ctx, true);
                if let Some(id) = say.id {
                    self.select(&id);
                }
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        if list.is_empty() {
            ui.label(RichText::new(tr!("card.empty")).size(10.5).color(theme::muted()));
        }
        let now = sessions::now_ms();
        egui::ScrollArea::vertical().id_salt("card-list").max_height(140.0).auto_shrink([false, true]).show(ui, |ui| {
        for s in list {
            let sel = self.chat_open && Some(&s.id) == self.chat_id.as_ref();
            let r = Frame::new()
                .fill(if sel { theme::accent().gamma_multiply(0.14) } else { Color32::TRANSPARENT })
                .corner_radius(5)
                .inner_margin(Margin::symmetric(4, 2))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 3.5, status_color(s));
                        let mut st = s.status.label();
                        if let (Status::Working, Some(t)) = (s.status, s.turn_started_at) {
                            st += &format!(" {}", fmt_dur(now - t));
                        }
                        if let Some(p) = s.context_pct {
                            st += &format!(" · {p}%");
                        } else if let Some(c) = s.context_tokens {
                            st += &format!(" · {}", fmt_num(c));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(st).size(9.5).color(status_color(s)));
                            ui.add(egui::Label::new(RichText::new(format!("#{} {}", s.slot, s.name)).size(10.5).strong().color(theme::text())).truncate());
                        });
                    });
                    let mut job = LayoutJob::default();
                    if s.status == Status::Working {
                        if let Some(sk) = &s.skill {
                            job.append(&format!("⚡{sk} "), 11.0, TextFormat { font_id: FontId::proportional(10.0), color: theme::special(), ..Default::default() });
                        }
                    }
                    job.append(&shorten(&s.detail(), 120), if job.is_empty() { 11.0 } else { 0.0 }, TextFormat { font_id: FontId::proportional(10.0), color: theme::muted(), ..Default::default() });
                    ui.add(egui::Label::new(job).truncate());
                })
                .response
                .interact(Sense::click())
                .on_hover_text(&s.cwd);
            if r.clicked() {
                let ctx = ui.ctx().clone();
                let id = s.id.clone();
                self.set_chat(&ctx, true);
                self.select(&id);
            }
            self.session_menu(&r, s);
        }
        });
        {
            ui.add_space(3.0);
            let b = egui::Button::new(RichText::new(tr!("card.new")).size(10.5).color(theme::accent()))
                .fill(theme::accent().gamma_multiply(0.12))
                .stroke(Stroke::new(1.0, theme::accent().gamma_multiply(0.35)))
                .min_size(Vec2::new(ui.available_width(), 20.0));
            if ui.add(b).clicked() {
                let ctx = ui.ctx().clone();
                self.set_chat(&ctx, true);
                self.open_picker(None);
            }
        }
    }

    /* ---------------- drawing: chat ---------------- */
    fn draw_chat(&mut self, ui: &mut egui::Ui, list: &[SessionInfo]) {
        let cur = self.chat_id.as_ref().and_then(|id| list.iter().find(|s| &s.id == id)).cloned();
        let show_picker = self.picker_open || list.is_empty();

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let tabs_w = (ui.available_width() - 218.0).max(80.0);
            egui::ScrollArea::horizontal().id_salt("chat-tabs").max_width(tabs_w).auto_shrink([true, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
            for s in list {
                let sel = !show_picker && cur.as_ref().map(|c| c.id == s.id).unwrap_or(false);
                let key = if s.slot <= 9 { format!("  ⌘{}", s.slot) } else { String::new() };
                let txt = RichText::new(format!("● {}{key}", shorten(&s.name, 16))).size(10.5).color(if sel { theme::text() } else { theme::muted() });
                let b = egui::Button::new(txt)
                    .fill(if sel { theme::accent().gamma_multiply(0.18) } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0, if sel { theme::accent() } else { Color32::TRANSPARENT }));
                let r = ui.add(b);
                let dot = r.rect.left_center() + Vec2::new(9.0, 0.0);
                ui.painter().circle_filled(dot, 3.5, status_color(s));
                if r.clicked() {
                    self.select(&s.id.clone());
                }
                if sel {
                    r.scroll_to_me(None);
                }
                self.session_menu(&r, s);
            }
            });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ctx = ui.ctx().clone();
                if ui.button("✕").on_hover_text(tr!("chat.collapse")).clicked() {
                    self.set_chat(&ctx, false);
                }
                if ui.button("⤢").on_hover_text(tr!("chat.big")).clicked() {
                    self.panel_open = true;
                    self.panel_id = self.chat_id.clone();
                }
                if let Some(s) = &cur {
                    if ui.button("⌨").on_hover_text(tr!("menu.vscode")).clicked() {
                        self.menu_action = Some((s.id.clone(), SessAction::VsCode));
                    }
                }
                let term_mode = self.state.config.lock().unwrap().project.chat_terminal;
                if ui.selectable_label(term_mode, RichText::new(">_").monospace()).on_hover_text(tr!("chat.term_mode")).clicked() {
                    match self.state.update_project(|p| p.chat_terminal = !term_mode) {
                        Ok(()) if !term_mode => crate::ask::clear_all(&self.state),
                        Ok(()) => {}
                        Err(e) => self.err(e),
                    }
                }
                if !term_mode && ui.selectable_label(self.screen_forced, "▣").on_hover_text(tr!("chat.screen")).clicked() {
                    self.screen_forced = !self.screen_forced;
                }
                if ui.add(egui::Button::new(RichText::new(tr!("chat.new")).color(theme::accent()).strong())).clicked() {
                    if show_picker && !list.is_empty() {
                        self.picker_open = false;
                    } else {
                        self.open_picker(None);
                    }
                }
            });
        });

        let sub = if show_picker {
            match &self.pending {
                Some(p) => tr!("chat.pick_send", text = shorten(p, 70)),
                None => tr!("chat.pick_hint"),
            }
        } else if let Some(s) = &cur {
            let mut parts = vec![];
            if let Some(t) = &s.title {
                parts.push(t.clone());
            }
            parts.push(home(&s.cwd));
            if let (None, Some(c)) = (s.context_pct, s.context_tokens) {
                parts.push(format!("ctx {}", fmt_num(c)));
            }
            if let Some(k) = &s.skill {
                parts.push(format!("⚡ {k}"));
            }
            if let Some(t) = &s.todo {
                parts.push(format!("📝 {t}"));
            }
            parts.join(" · ")
        } else {
            String::new()
        };
        ui.horizontal(|ui| {
            let term_mode = self.state.config.lock().unwrap().project.chat_terminal;
            if let Some(p) = cur.as_ref().filter(|_| !show_picker && !term_mode).and_then(|s| s.context_pct) {
                ctx_meter(ui, p, 9.5);
            }
            ui.add(egui::Label::new(RichText::new(sub).size(9.5).color(theme::muted())).truncate());
        });
        ui.separator();

        let term_mode = self.state.config.lock().unwrap().project.chat_terminal;
        if let Some(s) = cur.as_ref().filter(|_| term_mode && !show_picker) {
            let in_panel = self.panel_open && self.panel_id.as_deref() == Some(s.id.as_str());
            if in_panel {
                ui.centered_and_justified(|ui| ui.label(RichText::new(tr!("chat.in_panel")).color(theme::muted())));
            } else {
                self.chat_term.show(ui, &self.state, &s.id);
            }
            return;
        }

        let bottom_h = 74.0
            + if !show_picker && cur.as_ref().map(|s| matches!(s.status, Status::Working | Status::Starting | Status::NeedsInput)).unwrap_or(false) { 20.0 } else { 0.0 }
            + if self.screen_wanted(&cur, show_picker) { 200.0 } else { 0.0 };
        let body_h = (ui.available_height() - bottom_h).max(80.0);

        ui.allocate_ui(Vec2::new(ui.available_width(), body_h), |ui| {
            ui.set_min_height(body_h);
            if show_picker {
                self.draw_picker(ui);
            } else if let Some(s) = &cur {
                let in_panel = self.panel_open && self.panel_id.as_deref() == Some(s.id.as_str());
                if in_panel || !self.draw_ask(ui, &s.id) {
                    self.draw_log(ui, s);
                }
            }
        });

        if let Some(s) = cur.as_ref().filter(|_| !show_picker) {
            if matches!(s.status, Status::Working | Status::Starting | Status::NeedsInput) {
                let mut parts = vec![s.detail()];
                if let (Status::Working, Some(t)) = (s.status, s.turn_started_at) {
                    parts.push(fmt_dur(sessions::now_ms() - t));
                    if s.tool_count > 0 {
                        parts.push(tr!("chat.tools", n = s.tool_count));
                    }
                    if let Some(k) = &s.skill {
                        parts.push(format!("⚡{k}"));
                    }
                    parts.push(tr!("chat.stop_hint"));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                }
                let t = ui.ctx().input(|i| i.time);
                let spin = ["✻", "✶", "✳", "✢", "·", "✢", "✳", "✶"][((t * 8.0) as usize) % 8];
                let (icon, c) = if s.status == Status::NeedsInput { ("◆", theme::waiting()) } else { (spin, theme::accent()) };
                ui.add(egui::Label::new(RichText::new(format!("{icon} {}", parts.join(" · "))).font(FontId::monospace(10.5)).color(c)).truncate());
            }
        }

        if self.screen_wanted(&cur, show_picker) {
            if let Some(s) = &cur {
                let text = sessions::screen_text(&self.state, &s.id).unwrap_or_default();
                let tail: Vec<&str> = text.lines().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect();
                Frame::new().fill(Color32::from_black_alpha(90)).corner_radius(5).inner_margin(Margin::same(5)).show(ui, |ui| {
                    egui::ScrollArea::both().id_salt("screen").max_height(150.0).stick_to_bottom(true).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(tail.join("\n")).font(FontId::monospace(9.0)).color(Color32::from_rgb(201, 212, 222))).extend());
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("chat.reply")).size(10.0).color(theme::muted()));
                        for (label, data) in KEYS {
                            let hint = match label {
                                "Esc" => "⌘.".to_string(),
                                "Enter" => "⌥⏎".into(),
                                "↑" => "⌥↑".into(),
                                "↓" => "⌥↓".into(),
                                d => format!("⌥{d}"),
                            };
                            if ui.small_button(format!("{label} {hint}")).clicked() {
                                self.send_key(data);
                            }
                        }
                    });
                });
            }
        }

        if let Some((e, at)) = &self.error {
            if at.elapsed().as_secs() < 5 {
                ui.label(RichText::new(e).size(10.0).color(theme::alert()));
            }
        }
        self.draw_input(ui, &cur, show_picker);
    }

    fn screen_wanted(&self, cur: &Option<SessionInfo>, show_picker: bool) -> bool {
        !show_picker
            && cur
                .as_ref()
                .filter(|s| crate::ask::pending(&self.state, &s.id).is_none())
                .map(|s| self.screen_forced || s.screen_prompt || matches!(s.status, Status::NeedsInput | Status::Starting))
                .unwrap_or(false)
    }

    fn draw_input(&mut self, ui: &mut egui::Ui, cur: &Option<SessionInfo>, show_picker: bool) {
        let id = egui::Id::unique("prompt");
        let focused = ui.memory(|m| m.has_focus(id));
        let menu_mode = self.input.is_empty() && self.screen_wanted(cur, show_picker) && cur.as_ref().map(|s| s.status != Status::Working || s.screen_prompt).unwrap_or(false);
        if menu_mode {
            for (k, seq) in [(Key::ArrowUp, "\x1b[A"), (Key::ArrowDown, "\x1b[B"), (Key::Enter, "\r")] {
                if ui.input_mut(|i| i.consume_key(Modifiers::NONE, k)) {
                    self.send_key(seq);
                }
            }
        }
        if focused && !show_picker && !menu_mode {
            let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            if enter {
                self.send();
            }
            let empty_or_hist = self.input.is_empty() || self.hist.is_some();
            if empty_or_hist {
                let prompts: Vec<String> = self.chat_cache.2.iter().filter(|m| m.role == "user").map(|m| m.text.clone()).rev().collect();
                if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) && !prompts.is_empty() {
                    let n = self.hist.map(|h| (h + 1).min(prompts.len() - 1)).unwrap_or(0);
                    self.hist = Some(n);
                    self.input = prompts[n].clone();
                }
                if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                    match self.hist {
                        Some(0) | None => {
                            self.hist = None;
                            self.input.clear();
                        }
                        Some(h) => {
                            self.hist = Some(h - 1);
                            self.input = prompts.get(h - 1).cloned().unwrap_or_default();
                        }
                    }
                }
            }
        }
        ui.horizontal(|ui| {
            let hint = if menu_mode {
                tr!("input.menu")
            } else if cur.is_some() {
                tr!("input.chat")
            } else {
                tr!("input.new")
            };
            let te = egui::TextEdit::multiline(&mut self.input)
                .id(id)
                .hint_text(hint)
                .desired_rows(1)
                .font(FontId::proportional(12.0))
                .desired_width(ui.available_width() - 40.0);
            let r = egui::ScrollArea::vertical().id_salt("input").max_height(120.0).show(ui, |ui| ui.add(te)).inner;
            if r.changed() {
                self.hist = None;
            }
            if self.focus_input && !show_picker {
                r.request_focus();
                self.focus_input = false;
            }
            let send = egui::Button::new(RichText::new("➤").color(theme::on_accent())).fill(theme::accent()).min_size(Vec2::new(32.0, 28.0));
            if ui.add(send).clicked() {
                self.send();
            }
        });
    }

    fn draw_picker(&mut self, ui: &mut egui::Ui) {
        let rows = self.picker_rows();
        let n = rows.len();
        let (down, up, right, left, tab, stab, enter, back) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowRight),
                i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                i.consume_key(Modifiers::NONE, Key::Tab),
                i.consume_key(Modifiers::SHIFT, Key::Tab),
                i.consume_key(Modifiers::NONE, Key::Enter),
                self.picker_filter.is_empty() && i.key_pressed(Key::Backspace),
            )
        });
        if n > 0 {
            if down || tab {
                self.picker_sel = (self.picker_sel + 1) % n;
            }
            if up || stab {
                self.picker_sel = (self.picker_sel + n - 1) % n;
            }
        }
        self.picker_sel = self.picker_sel.min(n.saturating_sub(1));
        let filtering = !self.picker_filter.is_empty();
        if enter || (right && self.picker_stage == 0 && !filtering) {
            if let Some(row) = rows.get(self.picker_sel) {
                self.picker_activate(row.3.clone());
                return;
            }
        }
        if self.picker_stage == 1 && ((left && !filtering) || back) {
            self.picker_back();
            return;
        }

        ui.horizontal(|ui| {
            if self.picker_stage == 1 {
                let (label, _, color) = self.group_label(&self.picker_group);
                if ui.button(RichText::new("‹").strong()).on_hover_text(tr!("picker.back")).clicked() {
                    self.picker_back();
                }
                ui.label(RichText::new(label).strong().color(color));
                ui.label(RichText::new(tr!("picker.repo_hint")).size(10.0).color(theme::dim()));
            } else {
                ui.label(RichText::new(tr!("picker.title")).strong().color(theme::accent()));
                ui.label(RichText::new(tr!("picker.group_hint")).size(10.0).color(theme::dim()));
            }
        });
        let fid = egui::Id::unique("pk-filter");
        let hint = if self.picker_stage == 1 { tr!("picker.filter_repo") } else { tr!("picker.filter_all") };
        let r = ui.add(egui::TextEdit::singleline(&mut self.picker_filter).id(fid).hint_text(hint).desired_width(f32::INFINITY));
        if r.changed() {
            self.picker_sel = 0;
        }
        let nothing_focused = ui.memory(|m| m.focused().is_none());
        if self.focus_input || nothing_focused {
            r.request_focus();
            self.focus_input = false;
        }

        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("pk-list").auto_shrink([false, false]).show(ui, |ui| {
            if rows.is_empty() {
                ui.label(RichText::new(tr!("picker.nothing")).color(theme::muted()));
            }
            let w = ui.available_width();
            for (j, (label, sub, color, _)) in rows.iter().enumerate() {
                let sel = j == self.picker_sel;
                let mut job = inline_job(label, 12.0, if sel { theme::text() } else { *color });
                if !sub.is_empty() {
                    job.append(&format!("   {sub}"), 0.0, TextFormat { font_id: FontId::proportional(9.5), color: theme::dim(), ..Default::default() });
                }
                job.wrap.max_width = w - 40.0;
                job.wrap.max_rows = 1;
                let b = egui::Button::new(job)
                    .fill(if sel { color.gamma_multiply(0.2) } else { Color32::from_white_alpha(5) })
                    .stroke(Stroke::new(1.0, if sel { *color } else { Color32::TRANSPARENT }))
                    .min_size(Vec2::new(w, 26.0));
                let r = ui.add(b);
                if sel {
                    let arrow = if self.picker_stage == 0 && !filtering { "›" } else { "⏎" };
                    ui.painter().text(r.rect.right_center() - Vec2::new(10.0, 0.0), egui::Align2::RIGHT_CENTER, arrow, FontId::proportional(12.0), *color);
                    r.scroll_to_me(None);
                }
                if r.hovered() && ui.input(|i| i.pointer.delta().length_sq() > 0.0) {
                    self.picker_sel = j;
                }
                if r.clicked() {
                    clicked = Some(j);
                }
            }
        });
        if let Some(j) = clicked {
            if let Some(row) = rows.get(j) {
                self.picker_activate(row.3.clone());
            }
        }
    }

    fn draw_log(&mut self, ui: &mut egui::Ui, s: &SessionInfo) {
        let rev = self.state.chat_rev(&s.id);
        if self.chat_cache.0 != s.id || self.chat_cache.1 != rev {
            let (rev, msgs) = self.state.chat(&s.id);
            self.chat_cache = (s.id.clone(), rev, msgs);
        }
        if s.unseen {
            self.state.mark_seen(&s.id);
        }
        let msgs = self.chat_cache.2.clone();
        egui::ScrollArea::vertical()
            .id_salt(("log", &s.id))
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if msgs.is_empty() {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new(tr!("log.empty")).color(theme::muted())));
                }
                for m in &msgs {
                    self.draw_item(ui, m, &s.cwd);
                }
            });
    }

    fn draw_item(&mut self, ui: &mut egui::Ui, m: &ChatMsg, cwd: &str) {
        let mut clicked = None;
        self.draw_item_inner(ui, m, cwd, &mut clicked);
        if let Some(t) = clicked {
            self.open_link = Some(t);
        }
    }

    fn draw_item_inner(&mut self, ui: &mut egui::Ui, m: &ChatMsg, cwd: &str, clicked: &mut Option<crate::links::Target>) {
        let gutter = |ui: &mut egui::Ui, g: &str, c: Color32| {
            ui.add_sized(Vec2::new(12.0, 14.0), egui::Label::new(RichText::new(g).font(FontId::monospace(11.0)).color(c)));
        };
        match (m.role, &m.tool) {
            ("tool", Some(t)) => {
                let open = self.open_tools.contains(&t.id);
                let c = match t.status {
                    "running" => theme::working(),
                    "error" => theme::alert(),
                    _ => theme::done(),
                };
                let (label, lc) = match t.kind {
                    "skill" => ("⚡ Skill".to_string(), theme::special()),
                    "agent" => ("Agent".to_string(), Color32::from_rgb(255, 154, 213)),
                    "todo" => ("Todo".to_string(), theme::waiting()),
                    _ => (t.name.clone(), Color32::WHITE),
                };
                ui.horizontal_top(|ui| {
                    gutter(ui, "●", c);
                    ui.vertical(|ui| {
                        let mut job = LayoutJob::default();
                        job.append(&label, 0.0, TextFormat { font_id: FontId::monospace(10.5), color: lc, ..Default::default() });
                        if !t.summary.is_empty() {
                            job.append(&format!("({})", t.summary), 0.0, TextFormat { font_id: FontId::monospace(10.5), color: theme::muted(), ..Default::default() });
                        }
                        let lab = if open { egui::Label::new(job).wrap() } else { egui::Label::new(job).truncate() };
                        let mut toggle = false;
                        ui.horizontal(|ui| {
                            if let Some(target) = t.path.as_deref().and_then(|p| crate::links::find(p, cwd).into_iter().next()).map(|(_, t)| t) {
                                let b = ui.small_button("↗").on_hover_text(format!("{}\n{}", target.label(), tr!("link.tip")));
                                if b.clicked() {
                                    *clicked = Some(target);
                                }
                            }
                            toggle = ui.add(lab.sense(Sense::click())).clicked();
                        });
                        if toggle && !self.open_tools.remove(&t.id) {
                            self.open_tools.insert(t.id.clone());
                        }
                        if t.kind == "todo" {
                            if let Some(d) = &t.detail {
                                ui.add(egui::Label::new(RichText::new(d).font(FontId::monospace(10.5)).color(theme::text())).wrap());
                            }
                            return;
                        }
                        if open {
                            if let Some(d) = &t.detail {
                                code_block(ui, d, Color32::from_rgb(212, 221, 230));
                            }
                        }
                        let rc = if t.status == "error" { Color32::from_rgb(255, 128, 149) } else { theme::dim() };
                        match &t.result {
                            Some(r) => {
                                let shown: String = if open { r.clone() } else { r.lines().take(2).collect::<Vec<_>>().join("\n") };
                                ui.add(egui::Label::new(RichText::new(format!("└ {shown}")).font(FontId::monospace(10.0)).color(rc)).wrap());
                                if !open && t.result_lines > 2 {
                                    ui.label(RichText::new(tr!("log.more_lines", n = t.result_lines - 2)).font(FontId::monospace(9.5)).color(theme::dim()));
                                }
                            }
                            None if t.status == "running" => {
                                ui.label(RichText::new(tr!("log.running")).font(FontId::monospace(10.0)).color(theme::dim()));
                            }
                            None => {}
                        }
                    });
                });
            }
            ("user", _) => {
                ui.horizontal_top(|ui| {
                    gutter(ui, "›", theme::muted());
                    Frame::new().fill(Color32::from_white_alpha(14)).corner_radius(5).inner_margin(Margin::symmetric(7, 4)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        linked_text(ui, &m.text, 12.0, Color32::WHITE, cwd, clicked);
                    });
                });
            }
            ("assistant", _) => {
                ui.horizontal_top(|ui| {
                    gutter(ui, "●", theme::accent());
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        markdown(ui, &m.text, cwd, clicked);
                    });
                });
            }
            _ => {
                ui.horizontal_top(|ui| {
                    gutter(ui, "!", theme::waiting());
                    ui.add(egui::Label::new(RichText::new(&m.text).size(11.0).color(theme::waiting())).wrap());
                });
            }
        }
    }

    fn check_ask(&mut self, ctx: &egui::Context) {
        if self.ask_watch.elapsed() > std::time::Duration::from_millis(250) {
            self.ask_watch = Instant::now();
            crate::ask::watch_terminal(&self.state);
        }
        if !self.state.asks.lock().unwrap().is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        let Some((id, sid)) = crate::ask::latest(&self.state) else { return };
        if id <= self.ask_seen {
            return;
        }
        self.ask_seen = id;
        let in_panel = self.panel_open && self.panel_id.as_deref() == Some(sid.as_str());
        if !in_panel {
            self.set_chat(ctx, true);
            self.select(&sid);
            self.picker_open = false;
        }
    }

    fn draw_ask(&mut self, ui: &mut egui::Ui, sid: &str) -> bool {
        if crate::ask::native_terminal(&self.state) {
            return false;
        }
        let Some((id, kind)) = crate::ask::pending(&self.state, sid) else { return false };
        self.ask_since.retain(|k, _| *k >= id);
        self.ask_feedback.retain(|k, _| *k >= id);
        let keys_ready = self.ask_since.entry(id).or_insert_with(Instant::now).elapsed() > std::time::Duration::from_millis(600);
        if !keys_ready {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(650));
        }
        match kind {
            crate::ask::Kind::Questions(qs) => self.draw_questions(ui, id, qs, keys_ready),
            crate::ask::Kind::Permission(p) => self.draw_perm(ui, id, p, keys_ready),
            crate::ask::Kind::Trust(folder) => self.draw_trust(ui, id, &folder, keys_ready),
        }
        true
    }

    fn draw_trust(&mut self, ui: &mut egui::Ui, id: u64, folder: &str, keys_ready: bool) {
        if let Some(f) = ui.memory(|m| m.focused()) {
            ui.memory_mut(|m| m.surrender_focus(f));
        }
        let mut choice: Option<bool> = None;
        let mut skip = false;
        if keys_ready {
            let (k1, k2) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Num1), i.consume_key(Modifiers::NONE, Key::Num2)));
            if k1 {
                choice = Some(true);
            } else if k2 {
                choice = Some(false);
            }
        }
        Frame::new()
            .fill(theme::waiting().gamma_multiply(0.07))
            .stroke(Stroke::new(1.0, theme::waiting().gamma_multiply(0.6)))
            .corner_radius(8)
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("📁 {}", tr!("trust.title"))).strong().size(13.0).color(theme::waiting()));
                ui.add_space(4.0);
                Frame::new().fill(Color32::from_black_alpha(90)).corner_radius(5).inner_margin(Margin::same(6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(home(folder)).font(FontId::monospace(11.5)).color(theme::text())).wrap());
                });
                ui.add_space(3.0);
                ui.add(egui::Label::new(RichText::new(tr!("trust.body")).size(11.0).color(theme::muted())).wrap());
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let yes = egui::Button::new(RichText::new(format!("1  {}", tr!("trust.yes"))).color(theme::on_accent()).strong()).fill(theme::accent());
                    if ui.add(yes).clicked() {
                        choice = Some(true);
                    }
                    if ui.add(egui::Button::new(RichText::new(format!("2  {}", tr!("trust.no"))).color(theme::alert()))).clicked() {
                        choice = Some(false);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("trust.keys")).size(9.5).color(theme::muted()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(tr!("ask.terminal")).clicked() {
                            skip = true;
                        }
                    });
                });
            });
        if let Some(yes) = choice {
            if let Err(e) = crate::ask::answer_trust(&self.state, id, yes) {
                self.err(e);
                crate::ask::dismiss_trust(&self.state, id);
            }
        } else if skip {
            crate::ask::dismiss_trust(&self.state, id);
        }
    }

    fn draw_perm(&mut self, ui: &mut egui::Ui, id: u64, p: crate::ask::Perm, keys_ready: bool) {
        use crate::ask::Decision;
        let fb_id = egui::Id::unique(("perm-feedback", id));
        let focused = ui.memory(|m| m.focused());
        let in_fb = focused == Some(fb_id);
        if let (Some(f), false) = (focused, in_fb) {
            ui.memory_mut(|m| m.surrender_focus(f));
        }
        let mut decision: Option<Decision> = None;
        let mut skip = false;
        let mut focus_fb = false;
        let second = if p.plan { Some(Decision::AcceptEdits) } else if p.rules.is_empty() { None } else { Some(Decision::Always) };
        if keys_ready {
            let (k1, k2, k3, cmd_enter) = ui.input_mut(|i| {
                (
                    !in_fb && i.consume_key(Modifiers::NONE, Key::Num1),
                    !in_fb && i.consume_key(Modifiers::NONE, Key::Num2),
                    !in_fb && i.consume_key(Modifiers::NONE, Key::Num3),
                    i.consume_key(Modifiers::COMMAND, Key::Enter),
                )
            });
            if k1 || (cmd_enter && !in_fb) {
                decision = Some(Decision::Allow);
            } else if k2 && second.is_some() {
                decision = second.clone();
            } else if k3 {
                focus_fb = true;
            } else if cmd_enter && in_fb {
                decision = Some(Decision::Deny(self.ask_feedback.get(&id).cloned().unwrap_or_default()));
            }
        }
        let title = self.state.config.lock().unwrap().project.user_title.clone();
        let heading = if p.plan { tr!("perm.plan_title") } else { tr!("perm.title", tool = p.tool) };
        let mut clicked = None;
        let fb = self.ask_feedback.entry(id).or_default();
        Frame::new()
            .fill(theme::waiting().gamma_multiply(0.07))
            .stroke(Stroke::new(1.0, theme::waiting().gamma_multiply(0.6)))
            .corner_radius(8)
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("🔐 {}", crate::mood::address(&heading, &title))).strong().size(13.0).color(theme::waiting()));
                ui.add_space(4.0);
                let avail = ui.available_height().max(240.0) - 110.0;
                if !p.subject.is_empty() {
                    Frame::new().fill(Color32::from_black_alpha(90)).corner_radius(5).inner_margin(Margin::same(6)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical()
                            .id_salt(("perm-subject", id))
                            .max_height((avail * 0.45).clamp(48.0, 160.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(RichText::new(&p.subject).font(FontId::monospace(11.5)).color(theme::text())).wrap());
                            });
                    });
                }
                if !p.detail.is_empty() {
                    ui.add_space(3.0);
                    let max_h = if p.plan { (avail * 0.8).max(120.0) } else { (avail * 0.35).clamp(40.0, 180.0) };
                    egui::ScrollArea::vertical().id_salt(("perm-detail", id)).max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                        if p.plan {
                            markdown(ui, &p.detail, "", &mut clicked);
                        } else if matches!(p.tool.as_str(), "Edit" | "MultiEdit") {
                            let mut job = LayoutJob::default();
                            for line in p.detail.lines() {
                                let c = if line.starts_with("+ ") {
                                    theme::done()
                                } else if line.starts_with("- ") {
                                    theme::alert()
                                } else {
                                    theme::muted()
                                };
                                job.append(&format!("{line}\n"), 0.0, egui::TextFormat::simple(FontId::monospace(10.5), c));
                            }
                            ui.add(egui::Label::new(job).wrap());
                        } else {
                            let mono = p.tool != "Bash" && p.tool != "WebFetch";
                            let font = if mono { FontId::monospace(10.5) } else { FontId::proportional(11.5) };
                            ui.add(egui::Label::new(RichText::new(&p.detail).font(font).color(theme::muted())).wrap());
                        }
                    });
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let primary = if p.plan { tr!("perm.plan_approve") } else { tr!("perm.allow") };
                    let b = egui::Button::new(RichText::new(format!("1  {primary}")).color(theme::on_accent()).strong()).fill(theme::accent());
                    if ui.add(b).clicked() {
                        decision = Some(Decision::Allow);
                    }
                    if let Some(d) = &second {
                        let label = if p.plan { tr!("perm.plan_auto") } else { tr!("perm.always") };
                        let mut r = ui.button(format!("2  {label}"));
                        if !p.rules.is_empty() {
                            r = r.on_hover_text(tr!("perm.always_tip", rules = p.rules.join(", ")));
                        }
                        if r.clicked() {
                            decision = Some(d.clone());
                        }
                    }
                    let deny = if p.plan { tr!("perm.plan_keep") } else { tr!("perm.deny") };
                    if ui.add(egui::Button::new(RichText::new(format!("3  {deny}")).color(theme::alert()))).clicked() {
                        decision = Some(Decision::Deny(fb.clone()));
                    }
                });
                ui.add_space(3.0);
                let te = ui.add(egui::TextEdit::singleline(fb).id(fb_id).hint_text(tr!("perm.feedback_hint")).desired_width(f32::INFINITY));
                if focus_fb {
                    te.request_focus();
                }
                if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    decision = Some(Decision::Deny(fb.clone()));
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if p.plan { tr!("perm.plan_keys") } else { tr!("perm.keys") }).size(9.5).color(theme::muted()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(tr!("ask.terminal")).clicked() {
                            skip = true;
                        }
                    });
                });
            });
        if clicked.is_some() {
            self.open_link = clicked;
        }
        if let Some(d) = decision {
            crate::ask::decide(&self.state, id, d);
            self.ask_feedback.remove(&id);
        } else if skip {
            crate::ask::skip(&self.state, id);
            self.ask_feedback.remove(&id);
        }
    }

    fn draw_questions(&mut self, ui: &mut egui::Ui, id: u64, qs: Vec<crate::ask::Question>, keys_ready: bool) {
        self.ask_drafts.retain(|k, _| *k >= id);
        let draft = self.ask_drafts.entry(id).or_insert_with(|| crate::ask::Draft::new(&qs));
        let mut submit = false;
        let mut skip = false;
        let other_id = |qi: usize| egui::Id::unique(("ask-other", id, qi));
        let focused = ui.memory(|m| m.focused());
        let in_other = focused.and_then(|f| (0..qs.len()).find(|&qi| other_id(qi) == f));
        if let (Some(f), None) = (focused, in_other) {
            ui.memory_mut(|m| m.surrender_focus(f));
        }
        let mut focus_other: Option<usize> = None;
        let mut moved = false;
        let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        let (up, down, tab, back_tab, cmd_enter) = if !keys_ready { Default::default() } else { ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Tab),
                i.consume_key(Modifiers::SHIFT, Key::Tab),
                i.consume_key(Modifiers::COMMAND, Key::Enter),
            )
        }) };
        if up || down {
            if let Some(f) = focused.filter(|_| in_other.is_some()) {
                ui.memory_mut(|m| m.surrender_focus(f));
            }
            draft.move_cursor(&qs, down);
            moved = true;
        }
        if tab || back_tab {
            if let Some(f) = focused.filter(|_| in_other.is_some()) {
                ui.memory_mut(|m| m.surrender_focus(f));
            }
            draft.jump_question(&qs, tab);
            moved = true;
        }
        if cmd_enter && draft.answers(&qs).is_some() {
            submit = true;
        }
        if keys_ready && in_other.is_none() && !submit {
            let (space, enter, digit) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::Space),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    digits.iter().position(|k| i.consume_key(Modifiers::NONE, *k)),
                )
            });
            let (qi, row) = draft.cursor;
            let q = &qs[qi];
            if let Some(n) = digit.filter(|n| *n <= q.options.len()) {
                if draft.activate(&qs, n) {
                    focus_other = Some(qi);
                } else if !q.multi {
                    if let Some(next) = draft.next_unanswered(&qs) {
                        draft.cursor = (next, 0);
                    }
                }
                moved = true;
            } else if space {
                if draft.activate(&qs, row) {
                    focus_other = Some(qi);
                }
            } else if enter {
                if !q.multi && !draft.is_on(&qs, qi, row) {
                    if draft.activate(&qs, row) {
                        focus_other = Some(qi);
                    }
                }
                if focus_other.is_none() {
                    if draft.answers(&qs).is_some() {
                        submit = true;
                    } else if let Some(next) = draft.next_unanswered(&qs).filter(|_| draft.answer(q, qi).is_some()) {
                        draft.cursor = (next, 0);
                        moved = true;
                    }
                }
            }
        }
        Frame::new()
            .fill(theme::accent().gamma_multiply(0.07))
            .stroke(Stroke::new(1.0, theme::accent().gamma_multiply(0.5)))
            .corner_radius(8)
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let title = self.state.config.lock().unwrap().project.user_title.clone();
                ui.label(RichText::new(format!("❓ {}", crate::mood::address(&tr!("ask.title"), &title))).strong().size(13.0).color(theme::accent()));
                ui.add_space(4.0);
                egui::ScrollArea::vertical().id_salt(("ask", id)).max_height((ui.available_height() * 0.6).max(160.0)).auto_shrink([false, true]).show(ui, |ui| {
                    for (qi, q) in qs.iter().enumerate() {
                        if qi > 0 {
                            ui.add_space(6.0);
                            ui.separator();
                        }
                        ui.horizontal(|ui| {
                            if !q.header.is_empty() {
                                Frame::new().fill(theme::accent().gamma_multiply(0.2)).corner_radius(4).inner_margin(Margin::symmetric(6, 1)).show(ui, |ui| {
                                    ui.label(RichText::new(&q.header).size(10.0).strong().color(theme::accent()));
                                });
                            }
                            ui.label(RichText::new(if q.multi { tr!("ask.multi") } else { tr!("ask.single") }).size(9.5).color(theme::muted()));
                        });
                        ui.add(egui::Label::new(RichText::new(&q.question).size(12.5).strong().color(theme::text())).wrap());
                        ui.add_space(3.0);
                        let other_label = tr!("ask.other");
                        for row in 0..=q.options.len() {
                            let (label, desc) = match q.options.get(row) {
                                Some(o) => (format!("{}. {}", row + 1, o.label), o.description.as_str()),
                                None => (format!("{}. {other_label}", row + 1), ""),
                            };
                            let cur = draft.cursor == (qi, row);
                            let r = option_row(ui, (id, qi, row), q.multi, draft.is_on(&qs, qi, row), cur, &label, desc);
                            if cur && moved {
                                r.scroll_to_me(None);
                            }
                            if r.clicked() {
                                draft.cursor = (qi, row);
                                if draft.activate(&qs, row) {
                                    focus_other = Some(qi);
                                }
                            }
                        }
                        if draft.other_on[qi] {
                            let te = ui.add(
                                egui::TextEdit::singleline(&mut draft.other[qi])
                                    .id(other_id(qi))
                                    .hint_text(tr!("ask.other_hint"))
                                    .desired_width(f32::INFINITY),
                            );
                            if focus_other == Some(qi) {
                                te.request_focus();
                            }
                            if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                if draft.answers(&qs).is_some() {
                                    submit = true;
                                } else if let Some(next) = draft.next_unanswered(&qs) {
                                    draft.cursor = (next, 0);
                                }
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                let ready = draft.answers(&qs).is_some();
                ui.horizontal(|ui| {
                    let send = egui::Button::new(RichText::new(tr!("ask.submit")).color(theme::on_accent()).strong()).fill(theme::accent());
                    let r = ui.add_enabled(ready, send);
                    if !ready {
                        r.on_disabled_hover_text(tr!("ask.missing"));
                    } else if r.clicked() {
                        submit = true;
                    }
                    if ui.button(tr!("ask.terminal")).clicked() {
                        skip = true;
                    }
                });
                ui.label(RichText::new(tr!("ask.keys")).size(9.5).color(theme::muted()));
            });
        if submit {
            if let Some(a) = self.ask_drafts.get(&id).and_then(|d| d.answers(&qs)) {
                crate::ask::answer(&self.state, id, a);
                self.ask_drafts.remove(&id);
            }
        } else if skip {
            crate::ask::skip(&self.state, id);
            self.ask_drafts.remove(&id);
        }
    }

    fn draw_help(&mut self, ctx: &egui::Context) {
        egui::Window::new(tr!("help.title")).id(egui::Id::unique("help-window"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let rows = [
                    ("⌘⇧M", "help.toggle"),
                    ("⌘N", "help.new"),
                    ("⌘1 – ⌘9", "help.switch"),
                    ("⌘[  ⌘]", "help.prevnext"),
                    ("⌘.", "help.esc"),
                    ("⌥1 ⌥2 ⌥3 ⌥↑ ⌥↓ ⌥⏎", "help.keys"),
                    ("⌘T", "help.screen"),
                    ("⌘E", "help.tool"),
                    ("⌘O", "help.panel"),
                    ("⌘⇧O", "help.other"),
                    ("⌘⇧W ×2", "help.close"),
                    ("↑ ↓", "help.history"),
                    ("Esc", "help.esc2"),
                ];
                egui::Grid::new("help").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                    for (k, v) in rows {
                        ui.label(RichText::new(k).monospace().color(theme::accent()));
                        ui.label(tr!(v));
                        ui.end_row();
                    }
                });
                ui.label(RichText::new(tr!("help.dismiss")).size(10.0).color(theme::muted()));
            });
    }

    /* ---------------- big panel ---------------- */
    fn draw_panel(&mut self, ctx: &egui::Context, list: &[SessionInfo]) {
        if !self.panel_open {
            return;
        }
        if self.panel_id.as_ref().map(|id| !list.iter().any(|s| &s.id == id)).unwrap_or(true) {
            self.panel_id = list.first().map(|s| s.id.clone());
        }
        let builder = egui::ViewportBuilder::default().with_title("Ani Agent").with_inner_size([1120.0, 740.0]).with_min_inner_size([700.0, 420.0]);
        let mut close = false;
        let mut new_session = false;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("panel"), builder, |ui, _| {
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                close = true;
            }
            if ui.ctx().input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W)) {
                close = true;
            }
            for (n, k) in [(1, Key::Num1), (2, Key::Num2), (3, Key::Num3), (4, Key::Num4), (5, Key::Num5), (6, Key::Num6), (7, Key::Num7), (8, Key::Num8), (9, Key::Num9)] {
                if ui.ctx().input_mut(|i| i.consume_key(Modifiers::COMMAND, k)) {
                    if let Some(s) = list.iter().find(|s| s.slot == n) {
                        self.panel_id = Some(s.id.clone());
                    }
                }
            }
            if ui.ctx().input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::T)) {
                new_session = true;
            }
            egui::Panel::bottom("ticker").exact_size(26.0).show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if list.is_empty() {
                        ui.label(RichText::new(tr!("panel.idle")).size(11.0).color(theme::muted()));
                    }
                    for s in list {
                        ui.label(RichText::new("●").color(status_color(s)));
                        ui.label(RichText::new(format!("#{} {}", s.slot, s.name)).strong().size(11.0));
                        ui.add(egui::Label::new(RichText::new(format!("{} · {}", s.status.label(), shorten(&s.detail(), 60))).size(11.0).color(theme::muted())).truncate());
                        ui.separator();
                    }
                });
            });
            egui::Panel::left("side").exact_size(270.0).show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Sessions").strong().color(theme::accent()));
                    ui.label(RichText::new(list.len().to_string()).color(theme::muted()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(tr!("panel.new")).clicked() {
                            new_session = true;
                        }
                        if ui.selectable_label(self.panel_settings, "⚙").on_hover_text(tr!("panel.settings")).clicked() {
                            self.panel_settings = !self.panel_settings;
                        }
                    });
                });
                ui.add_space(4.0);
                let list_h = (ui.available_height() - 130.0).max(120.0);
                egui::ScrollArea::vertical().id_salt("side-list").max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
                for s in list {
                    let sel = self.panel_id.as_ref() == Some(&s.id);
                    let r = Frame::new()
                        .fill(if sel { theme::accent().gamma_multiply(0.14) } else { Color32::from_white_alpha(6) })
                        .stroke(Stroke::new(1.0, if sel { theme::accent() } else { Color32::from_white_alpha(16) }))
                        .corner_radius(8)
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("#{}", s.slot)).strong().color(status_color(s)));
                                ui.add(egui::Label::new(RichText::new(&s.name).strong()).truncate());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(s.status.label()).size(10.5).color(status_color(s)));
                                });
                            });
                            ui.add(egui::Label::new(RichText::new(shorten(&s.detail(), 160)).size(11.0).color(theme::muted())).wrap());
                            if let Some(p) = s.context_pct {
                                ctx_meter(ui, p, 10.0);
                            } else if let Some(c) = s.context_tokens {
                                ui.label(RichText::new(format!("ctx {}", fmt_num(c))).size(10.0).color(theme::dim()));
                            }
                        })
                        .response
                        .interact(Sense::click());
                    if r.clicked() {
                        self.panel_id = Some(s.id.clone());
                        self.panel_settings = false;
                        self.state.mark_seen(&s.id);
                    }
                    self.session_menu(&r, s);
                    ui.add_space(4.0);
                }
                });
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    if let Some(u) = self.state.usage.lock().unwrap().clone() {
                        let total = |t: &crate::usage::Tokens| t.input + t.output + t.cache_write;
                        for m in u.by_model.iter().take(3).rev() {
                            ui.label(RichText::new(format!("{}  {}", m.model.trim_start_matches("claude-"), fmt_num(total(&m.tokens)))).size(10.5).color(theme::muted()));
                        }
                        if let (Some(_), Some(end)) = (u.block_start, u.block_end) {
                            ui.label(RichText::new(tr!("panel.five", n = fmt_num(total(&u.block)), rate = fmt_num(u.burn_per_min), at = hm(end))).size(10.5));
                        }
                        ui.label(RichText::new(format!("in {} · out {} · cache+ {} · cache↺ {}", fmt_num(u.today.input), fmt_num(u.today.output), fmt_num(u.today.cache_write), fmt_num(u.today.cache_read))).size(10.0).color(theme::muted()));
                        ui.label(RichText::new(tr!("panel.today", n = fmt_num(total(&u.today)), m = u.today_messages)).strong().color(theme::accent()));
                        ui.separator();
                    }
                });
            });
            egui::CentralPanel::default().show(ui, |ui| {
                if self.panel_settings {
                    self.settings.show(ui, &self.state, list);
                    let cmds = self.settings.take_cmds();
                    if !cmds.is_empty() {
                        self.cmds.lock().unwrap().extend(cmds);
                        ui.ctx().request_repaint();
                    }
                    return;
                }
                let Some(s) = self.panel_id.as_ref().and_then(|id| list.iter().find(|s| &s.id == id)).cloned() else {
                    ui.centered_and_justified(|ui| ui.label(RichText::new(tr!("panel.empty")).color(theme::muted())));
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("#{} {}", s.slot, s.name)).strong().size(14.0));
                    ui.label(RichText::new(s.status.label()).color(status_color(&s)));
                    ui.add(egui::Label::new(RichText::new(home(&s.cwd)).size(11.0).color(theme::muted())).truncate());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(tr!("menu.close")).clicked() {
                            sessions::close(&self.state, &s.id);
                        }
                        if ui.button(tr!("menu.vscode")).clicked() {
                            if let Err(e) = crate::links::open_folder(std::path::Path::new(&s.cwd)) {
                                self.err(tr!("err.vscode", e = e));
                            }
                        }
                        if ui.add_enabled(s.status == Status::Working, egui::Button::new(tr!("panel.stop"))).clicked() {
                            let _ = sessions::write(&self.state, &s.id, b"\x1b");
                        }
                    });
                });
                ui.add_space(4.0);
                if self.draw_ask(ui, &s.id) {
                    ui.add_space(6.0);
                }
                self.term.show(ui, &self.state, &s.id);
            });
        });
        if new_session {
            let ctx = ctx.clone();
            self.set_chat(&ctx, true);
            self.open_picker(None);
        }
        if close {
            self.panel_open = false;
        }
    }

    pub fn tray_title(list: &[SessionInfo]) -> Option<String> {
        let alerts = list.iter().filter(|s| s.alert()).count();
        let working = list.iter().filter(|s| s.status == Status::Working).count();
        match (alerts, working) {
            (0, 0) => None,
            (0, w) => Some(format!("⏳{w}")),
            (a, _) => Some(format!("🔴{a}")),
        }
    }
}

impl eframe::App for MikuApp {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.check_ask(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if theme::generation() != self.theme_gen {
            self.theme_gen = theme::generation();
            ctx.set_visuals(theme::visuals());
        }
        self.handle_cmds(&ctx);
        self.handle_position(&ctx);
        self.shortcuts(&ctx);
        let list = self.state.list();
        self.tray_title = Self::tray_title(&list);

        let full = ui.max_rect();
        if self.chat_open {
            let chat_rect = Rect::from_min_max(full.min + Vec2::new(2.0, 2.0), Pos2::new(full.max.x - 4.0, full.max.y - 252.0));
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(chat_rect));
            Frame::new()
                .fill(theme::glass())
                .stroke(Stroke::new(1.0, theme::accent().gamma_multiply(0.3)))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(8))
                .show(&mut cu, |ui| {
                    ui.set_min_size(chat_rect.size() - Vec2::splat(18.0));
                    ui.set_max_size(chat_rect.size() - Vec2::splat(18.0));
                    self.draw_chat(ui, &list);
                });
            if self.help {
                self.draw_help(&ctx);
            }
        }
        self.draw_bottom(ui, &list);
        self.draw_panel(&ctx, &list);
        self.apply_menu_action(&ctx);
        if let Some(t) = self.open_link.take() {
            if let Err(e) = crate::links::open(&t) {
                self.err(tr!("err.vscode", e = e));
            }
        }
    }
}

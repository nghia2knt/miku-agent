use crate::config::{collapse_home, expand_home, slug, ProjectConfig, ProjectGroup};
use crate::projects::hex;
use crate::sessions::{AppState, SessionInfo};
use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, Stroke};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const MIKU: Color32 = Color32::from_rgb(57, 197, 187);
const MUTED: Color32 = Color32::from_rgb(135, 150, 166);
const DIM: Color32 = Color32::from_rgb(95, 111, 128);
const RED: Color32 = Color32::from_rgb(255, 59, 92);
const AMBER: Color32 = Color32::from_rgb(255, 176, 32);
const PURPLE: Color32 = Color32::from_rgb(176, 124, 255);
const BLUE: Color32 = Color32::from_rgb(79, 140, 255);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Projects,
    General,
    ClaudeMd,
    Skills,
    Agents,
    Commands,
    ClaudeSettings,
    Mcp,
}

const TABS: [(Tab, &str); 8] = [
    (Tab::Projects, "📁 Dự án"),
    (Tab::General, "🎛 Chung"),
    (Tab::ClaudeMd, "📝 CLAUDE.md"),
    (Tab::Skills, "⚡ Skills"),
    (Tab::Agents, "🤖 Agents"),
    (Tab::Commands, "⌨ Commands"),
    (Tab::ClaudeSettings, "⚙ settings.json"),
    (Tab::Mcp, "🔌 MCP"),
];

#[derive(Clone)]
pub struct ClaudeItem {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub source: String,
}

pub struct SettingsUi {
    pub tab: Tab,
    draft: Option<ProjectConfig>,
    md_target: Option<PathBuf>,
    md_loaded: Option<PathBuf>,
    md_text: String,
    md_orig: String,
    md_exists: bool,
    items: Vec<ClaudeItem>,
    items_tab: Option<Tab>,
    filter: String,
    new_name: String,
    flash: Option<(String, bool, Instant)>,
}

fn claude_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_default().join(".claude")
}

fn open_text(path: &Path) {
    let _ = std::process::Command::new("open").arg("-t").arg(path).spawn();
}

fn reveal(path: &Path) {
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
}

fn color_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

pub fn frontmatter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let (mut name, mut desc) = (None, None);
    let mut block: Option<String> = None;
    let clean = |v: &str| v.trim().trim_matches('"').trim_matches('\'').to_string();
    for line in lines {
        if line.trim() == "---" {
            break;
        }
        if let Some(b) = block.as_mut() {
            if line.starts_with(' ') || line.starts_with('\t') || line.trim().is_empty() {
                if !line.trim().is_empty() {
                    if !b.is_empty() {
                        b.push(' ');
                    }
                    b.push_str(line.trim());
                }
                continue;
            }
            desc = Some(block.take().unwrap_or_default());
        }
        if let Some((k, v)) = line.split_once(':') {
            match k.trim() {
                "name" => name = Some(clean(v)),
                "description" => {
                    let v = v.trim();
                    if v.starts_with('>') || v.starts_with('|') || v.is_empty() {
                        block = Some(String::new());
                    } else {
                        desc = Some(clean(v));
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(b) = block {
        desc = Some(b);
    }
    (name.filter(|s| !s.is_empty()), desc.filter(|s| !s.is_empty()))
}

fn plugin_name(path: &Path, kind_dir: &str) -> String {
    let comps: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    let Some(i) = comps.iter().rposition(|c| c == kind_dir) else { return "plugin".into() };
    let mut j = i;
    while j > 0 {
        j -= 1;
        let c = &comps[j];
        if !c.chars().next().map(|ch| ch.is_ascii_digit()).unwrap_or(false) && c != "plugins" && c != "cache" {
            return c.clone();
        }
    }
    "plugin".into()
}

fn read_item(path: &Path, fallback: &str, source: String) -> ClaudeItem {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let (name, desc) = frontmatter(&text);
    ClaudeItem { name: name.unwrap_or_else(|| fallback.to_string()), description: desc.unwrap_or_default(), path: path.to_path_buf(), source }
}

fn scan_kind(tab: Tab, project_dirs: &[(String, PathBuf)]) -> Vec<ClaudeItem> {
    let kind_dir = match tab {
        Tab::Skills => "skills",
        Tab::Agents => "agents",
        _ => "commands",
    };
    let mut roots: Vec<(PathBuf, String)> = vec![(claude_dir().join(kind_dir), "user".into())];
    for (name, dir) in project_dirs {
        roots.push((dir.join(".claude").join(kind_dir), format!("project: {name}")));
    }
    let mut out = Vec::new();
    let collect = |root: &Path, source: &str, out: &mut Vec<ClaudeItem>| {
        if tab == Tab::Skills {
            for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
                let f = e.path().join("SKILL.md");
                if f.is_file() {
                    out.push(read_item(&f, &e.file_name().to_string_lossy(), source.to_string()));
                }
            }
        } else {
            for e in walkdir::WalkDir::new(root).max_depth(3).into_iter().flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "md").unwrap_or(false) && p.is_file() {
                    let stem = p.strip_prefix(root).unwrap_or(p).with_extension("").to_string_lossy().replace('/', ":");
                    out.push(read_item(p, &stem, source.to_string()));
                }
            }
        }
    };
    for (root, source) in &roots {
        collect(root, source, &mut out);
    }
    let plugins = claude_dir().join("plugins");
    for e in walkdir::WalkDir::new(&plugins).max_depth(7).into_iter().flatten() {
        let p = e.path();
        if !p.is_dir() || p.file_name().map(|n| n != kind_dir).unwrap_or(true) {
            continue;
        }
        let source = format!("plugin: {}", plugin_name(p, kind_dir));
        collect(p, &source, &mut out);
    }
    let mut seen = HashSet::new();
    out.retain(|i| seen.insert((i.source.clone(), i.name.clone())));
    out.sort_by(|a, b| (a.source != "user", &a.source, &a.name).cmp(&(b.source != "user", &b.source, &b.name)));
    out
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn session_dirs(list: &[SessionInfo]) -> Vec<(String, PathBuf)> {
    let mut seen = HashSet::new();
    list.iter()
        .filter(|s| seen.insert(s.cwd.clone()))
        .map(|s| (s.cwd.rsplit('/').next().unwrap_or(&s.cwd).to_string(), PathBuf::from(&s.cwd)))
        .collect()
}

impl SettingsUi {
    pub fn new() -> Self {
        Self {
            tab: Tab::Projects,
            draft: None,
            md_target: None,
            md_loaded: None,
            md_text: String::new(),
            md_orig: String::new(),
            md_exists: false,
            items: Vec::new(),
            items_tab: None,
            filter: String::new(),
            new_name: String::new(),
            flash: None,
        }
    }

    fn say(&mut self, msg: impl Into<String>, ok: bool) {
        self.flash = Some((msg.into(), ok, Instant::now()));
    }

    pub fn show(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>, list: &[SessionInfo]) {
        ui.horizontal_wrapped(|ui| {
            for (t, label) in TABS {
                if ui.selectable_label(self.tab == t, label).clicked() {
                    self.tab = t;
                    self.filter.clear();
                    self.new_name.clear();
                }
            }
            if let Some((msg, ok, at)) = &self.flash {
                if at.elapsed().as_secs() < 5 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(msg).color(if *ok { MIKU } else { RED }));
                    });
                }
            }
        });
        ui.separator();
        match self.tab {
            Tab::Projects => self.projects(ui, state),
            Tab::General => self.general(ui, state),
            Tab::ClaudeMd => self.claude_md(ui, list),
            Tab::Skills | Tab::Agents | Tab::Commands => self.items(ui, list),
            Tab::ClaudeSettings => self.claude_settings(ui, state),
            Tab::Mcp => self.mcp(ui, list),
        }
    }

    fn draft(&mut self, state: &AppState) -> &mut ProjectConfig {
        self.draft.get_or_insert_with(|| state.config.lock().unwrap().project.clone())
    }

    fn save_bar(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        let current = state.config.lock().unwrap().project.clone();
        let dirty = self.draft.as_ref().map(|d| *d != current).unwrap_or(false);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let save = egui::Button::new(RichText::new("💾 Lưu").strong().color(Color32::from_rgb(6, 32, 30))).fill(if dirty { MIKU } else { Color32::from_gray(70) });
            if ui.add_enabled(dirty, save).clicked() {
                if let Some(d) = self.draft.clone() {
                    match state.save_project(d) {
                        Ok(()) => {
                            self.draft = Some(state.config.lock().unwrap().project.clone());
                            self.say("Đã lưu config-project.yaml", true);
                        }
                        Err(e) => self.say(format!("Không lưu được: {e}"), false),
                    }
                }
            }
            if ui.add_enabled(dirty, egui::Button::new("↺ Hoàn tác")).clicked() {
                self.draft = Some(current.clone());
            }
            if ui.button("📄 Mở file YAML").clicked() {
                if !state.project_path.exists() {
                    let _ = state.save_project(current.clone());
                }
                open_text(&state.project_path);
            }
            ui.label(RichText::new(collapse_home(&state.project_path.to_string_lossy())).size(10.5).color(DIM));
            if dirty {
                ui.label(RichText::new("● chưa lưu").color(AMBER));
            }
        });
    }

    fn projects(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        let (first_run, title) = {
            let c = state.config.lock().unwrap();
            (c.first_run, c.project.user_title.clone())
        };
        if first_run {
            Frame::new().fill(MIKU.gamma_multiply(0.12)).stroke(Stroke::new(1.0, MIKU)).corner_radius(10).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(crate::mood::address("Chào anh! Lần đầu gặp nhau, mình cài đặt chút nha ✨", &title)).strong().size(15.0).color(MIKU));
                ui.add_space(4.0);
                ui.label("Thêm các thư mục chứa repo của bạn — mỗi thư mục là một nhóm dự án, các thư mục con bên trong là repo.");
                ui.label("Khi mở session mới chỉ cần ↑↓ chọn nhóm → ⏎ → ↑↓ chọn repo → ⏎.");
                ui.label(RichText::new("Cấu hình nằm trong config-project.yaml ở thư mục dữ liệu của app, không nằm trong source code.").color(MUTED));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("📁 Thêm thư mục dự án…").strong()).clicked() {
                        self.add_folder(state);
                    }
                    if ui.button("Để sau").clicked() {
                        let d = self.draft(state).clone();
                        let _ = state.save_project(d);
                    }
                });
            });
            ui.add_space(8.0);
        }

        ui.label(RichText::new("Nhóm dự án").strong().size(14.0));
        ui.label(RichText::new("Mỗi nhóm trỏ tới một thư mục; các thư mục con là repo hiện trong bộ chọn session.").color(MUTED));
        ui.add_space(6.0);
        let mut remove = None;
        let mut swap = None;
        let mut browse = None;
        let n = self.draft(state).projects.len();
        egui::ScrollArea::vertical().id_salt("proj-list").max_height(ui.available_height() - 90.0).show(ui, |ui| {
            egui::Grid::new("proj-grid").num_columns(5).spacing([8.0, 6.0]).striped(true).show(ui, |ui| {
                ui.label(RichText::new("Màu").color(DIM));
                ui.label(RichText::new("Tên").color(DIM));
                ui.label(RichText::new("Thư mục").color(DIM));
                ui.label(RichText::new("Repo").color(DIM));
                ui.label("");
                ui.end_row();
                let draft = self.draft.as_mut().expect("draft");
                for (i, g) in draft.projects.iter_mut().enumerate() {
                    let mut c = hex(&g.color);
                    if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
                        g.color = color_hex(c);
                    }
                    ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(130.0).hint_text("Tên nhóm"));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut g.root).desired_width(300.0).hint_text("~/code/team"));
                        if ui.small_button("Chọn…").clicked() {
                            browse = Some(i);
                        }
                    });
                    let root = PathBuf::from(expand_home(g.root.trim()));
                    if root.is_dir() {
                        let count = std::fs::read_dir(&root)
                            .map(|rd| rd.flatten().filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.')).count())
                            .unwrap_or(0);
                        ui.label(RichText::new(count.to_string()).color(MUTED));
                    } else {
                        ui.label(RichText::new("⚠ không có").color(AMBER));
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(i > 0, egui::Button::new("↑").small()).clicked() {
                            swap = Some((i, i - 1));
                        }
                        if ui.add_enabled(i + 1 < n, egui::Button::new("↓").small()).clicked() {
                            swap = Some((i, i + 1));
                        }
                        if ui.small_button(RichText::new("✕").color(RED)).on_hover_text("Xoá nhóm").clicked() {
                            remove = Some(i);
                        }
                    });
                    ui.end_row();
                }
            });
            if n == 0 {
                ui.label(RichText::new("Chưa có nhóm nào — bộ chọn session chỉ có Gần đây và Tự do.").color(MUTED));
            }
        });
        let draft = self.draft(state);
        if let Some(i) = remove {
            draft.projects.remove(i);
        }
        if let Some((a, b)) = swap {
            draft.projects.swap(a, b);
        }
        if let Some(i) = browse {
            if let Some(dir) = rfd::FileDialog::new().set_title("Chọn thư mục chứa repo").pick_folder() {
                let p = collapse_home(&dir.to_string_lossy());
                let g = &mut self.draft(state).projects[i];
                if g.name.trim().is_empty() {
                    g.name = dir.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_default();
                }
                g.root = p;
            }
            crate::platform::activate();
        }
        ui.horizontal(|ui| {
            if ui.button("📁 Thêm từ thư mục…").clicked() {
                self.add_folder(state);
            }
            if ui.button("＋ Thêm dòng trống").clicked() {
                let colors = ["#4f8cff", "#ff8a3d", "#b06bff", "#4cd28a", "#ff3b5c", "#39c5bb"];
                let d = self.draft(state);
                let color = colors[d.projects.len() % colors.len()].to_string();
                d.projects.push(ProjectGroup { color, ..Default::default() });
            }
        });
        self.save_bar(ui, state);
    }

    fn add_folder(&mut self, state: &Arc<AppState>) {
        let dir = rfd::FileDialog::new().set_title("Chọn thư mục chứa repo").pick_folder();
        crate::platform::activate();
        let Some(dir) = dir else { return };
        let colors = ["#4f8cff", "#ff8a3d", "#b06bff", "#4cd28a", "#ff3b5c", "#39c5bb"];
        let d = self.draft(state);
        let color = colors[d.projects.len() % colors.len()].to_string();
        let name = dir.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_else(|| "DỰ ÁN".into());
        d.projects.push(ProjectGroup { key: slug(&name), name, root: collapse_home(&dir.to_string_lossy()), color });
    }

    fn general(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        ui.label(RichText::new("Cá nhân hoá").strong().size(14.0));
        ui.add_space(4.0);
        let mut pick_ws = false;
        egui::Grid::new("general-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            let d = self.draft(state);
            ui.label("Miku gọi bạn là");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut d.user_title).desired_width(120.0).hint_text("anh"));
                let preview = crate::mood::address("Anh ơi, em xong việc cho anh rồi nè ✨", &d.user_title);
                ui.label(RichText::new(format!("ví dụ: “{preview}”")).italics().color(MUTED));
            });
            ui.end_row();
            ui.label("Lệnh chạy Claude");
            ui.vertical(|ui| {
                ui.add(egui::TextEdit::singleline(&mut d.claude_command).desired_width(360.0).font(egui::TextStyle::Monospace));
                ui.label(RichText::new("Thêm cờ mặc định, ví dụ: claude --model opus. Áp dụng cho session mở sau khi lưu.").size(10.5).color(DIM));
            });
            ui.end_row();
            ui.label("Workspace tự do");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut d.workspace).desired_width(300.0));
                if ui.small_button("Chọn…").clicked() {
                    pick_ws = true;
                }
            });
            ui.end_row();
        });
        if pick_ws {
            if let Some(dir) = rfd::FileDialog::new().set_title("Thư mục cho workspace tự do").pick_folder() {
                self.draft(state).workspace = collapse_home(&dir.to_string_lossy());
            }
            crate::platform::activate();
        }
        self.save_bar(ui, state);

        ui.add_space(12.0);
        ui.separator();
        ui.label(RichText::new("Thông báo").strong().size(14.0));
        let (mut sound, mut notify) = {
            let c = state.config.lock().unwrap();
            (c.sound, c.notify)
        };
        let a = ui.checkbox(&mut sound, "Âm thanh khi session xong / cần bạn").changed();
        let b = ui.checkbox(&mut notify, "Thông báo macOS (bấm vào để mở session)").changed();
        if a || b {
            let mut c = state.config.lock().unwrap();
            c.sound = sound;
            c.notify = notify;
            drop(c);
            state.save_config();
        }
        ui.add_space(12.0);
        ui.separator();
        ui.label(RichText::new("File của app").strong().size(14.0));
        let dir = crate::sessions::app_dir();
        for (label, p) in [
            ("Cấu hình cá nhân", state.project_path.clone()),
            ("Trạng thái app (vị trí avatar, thư mục gần đây)", state.config_path.clone()),
            ("Hook + statusline Miku gắn vào Claude", state.settings_path.clone()),
        ] {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.label(RichText::new(collapse_home(&p.to_string_lossy())).size(10.5).color(DIM));
                if p.exists() && ui.small_button("Mở").clicked() {
                    open_text(&p);
                }
            });
        }
        if ui.button("📂 Mở thư mục dữ liệu").clicked() {
            let _ = std::process::Command::new("open").arg(&dir).spawn();
        }
    }

    fn claude_md(&mut self, ui: &mut egui::Ui, list: &[SessionInfo]) {
        let global = claude_dir().join("CLAUDE.md");
        let mut targets: Vec<(String, PathBuf)> = vec![("Global — ~/.claude/CLAUDE.md".into(), global.clone())];
        for (name, dir) in session_dirs(list) {
            targets.push((format!("Dự án {name} — CLAUDE.md"), dir.join("CLAUDE.md")));
            let local = dir.join("CLAUDE.local.md");
            if local.exists() {
                targets.push((format!("Dự án {name} — CLAUDE.local.md"), local));
            }
        }
        let target = self.md_target.clone().filter(|t| targets.iter().any(|(_, p)| p == t)).unwrap_or(global);
        if self.md_loaded.as_ref() != Some(&target) {
            let text = std::fs::read_to_string(&target);
            self.md_exists = text.is_ok();
            self.md_text = text.unwrap_or_default();
            self.md_orig = self.md_text.clone();
            self.md_loaded = Some(target.clone());
        }
        let dirty = self.md_text != self.md_orig;
        ui.horizontal(|ui| {
            let current = targets.iter().find(|(_, p)| *p == target).map(|(l, _)| l.clone()).unwrap_or_default();
            egui::ComboBox::from_id_salt("md-target").selected_text(current).width(340.0).show_ui(ui, |ui| {
                for (label, p) in &targets {
                    if ui.selectable_label(*p == target, label).clicked() && !dirty {
                        self.md_target = Some(p.clone());
                    }
                }
            });
            let save = egui::Button::new(RichText::new(if self.md_exists { "💾 Lưu" } else { "💾 Tạo file" }).strong().color(Color32::from_rgb(6, 32, 30)))
                .fill(if dirty || !self.md_exists { MIKU } else { Color32::from_gray(70) });
            if ui.add_enabled(dirty || !self.md_exists, save).clicked() {
                let res = target.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| std::fs::write(&target, &self.md_text));
                match res {
                    Ok(()) => {
                        self.md_orig = self.md_text.clone();
                        self.md_exists = true;
                        self.say(format!("Đã lưu {}", collapse_home(&target.to_string_lossy())), true);
                    }
                    Err(e) => self.say(format!("Không lưu được: {e}"), false),
                }
            }
            if ui.button("↺ Đọc lại").clicked() {
                self.md_loaded = None;
            }
            if self.md_exists && ui.button("Mở trong editor").clicked() {
                open_text(&target);
            }
            if dirty {
                ui.label(RichText::new("● chưa lưu — lưu trước khi đổi file").color(AMBER));
            } else if !self.md_exists {
                ui.label(RichText::new("chưa có file").color(MUTED));
            }
        });
        ui.label(RichText::new("Claude đọc CLAUDE.md khi bắt đầu session — sửa ở đây áp dụng cho session mở sau.").size(10.5).color(DIM));
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("md-edit").auto_shrink([false, false]).show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.md_text)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(32)
                    .hint_text("# Hướng dẫn cho Claude\n\n- Quy tắc code…"),
            );
        });
    }

    fn items(&mut self, ui: &mut egui::Ui, list: &[SessionInfo]) {
        if self.items_tab != Some(self.tab) {
            self.items = scan_kind(self.tab, &session_dirs(list));
            self.items_tab = Some(self.tab);
        }
        let (what, dir, hint) = match self.tab {
            Tab::Skills => ("skill", claude_dir().join("skills"), "Skill = thư mục có SKILL.md; Claude tự dùng khi mô tả khớp yêu cầu."),
            Tab::Agents => ("agent", claude_dir().join("agents"), "Subagent = file .md có frontmatter name/description/tools."),
            _ => ("command", claude_dir().join("commands"), "Slash command = file .md; gọi bằng /tên-file trong Claude."),
        };
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(format!("Lọc {what}…")).desired_width(220.0));
            let q = self.filter.trim().to_lowercase();
            let n = self.items.iter().filter(|i| q.is_empty() || i.name.to_lowercase().contains(&q) || i.description.to_lowercase().contains(&q)).count();
            ui.label(RichText::new(format!("{n}/{} {what}", self.items.len())).color(MUTED));
            if ui.button("↻ Quét lại").clicked() {
                self.items_tab = None;
            }
            if ui.button("📂 Thư mục").clicked() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::process::Command::new("open").arg(&dir).spawn();
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text(format!("tên-{what}-mới")).desired_width(150.0));
            if ui.add_enabled(!self.new_name.trim().is_empty(), egui::Button::new(format!("＋ Tạo {what}"))).clicked() {
                let name = slug(&self.new_name);
                let (path, body) = match self.tab {
                    Tab::Skills => (
                        dir.join(&name).join("SKILL.md"),
                        format!("---\nname: {name}\ndescription: Mô tả ngắn khi nào Claude nên dùng skill này\n---\n\n# {name}\n\nHướng dẫn từng bước cho Claude…\n"),
                    ),
                    Tab::Agents => (
                        dir.join(format!("{name}.md")),
                        format!("---\nname: {name}\ndescription: Khi nào nên giao việc cho agent này\ntools: Read, Grep, Glob, Bash\n---\n\nBạn là agent chuyên…\n"),
                    ),
                    _ => (dir.join(format!("{name}.md")), "---\ndescription: Lệnh này làm gì\n---\n\nNội dung prompt. Dùng $ARGUMENTS để nhận tham số.\n".to_string()),
                };
                if path.exists() {
                    self.say(format!("{} đã tồn tại", collapse_home(&path.to_string_lossy())), false);
                } else {
                    let res = path.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| std::fs::write(&path, body));
                    match res {
                        Ok(()) => {
                            open_text(&path);
                            self.new_name.clear();
                            self.items_tab = None;
                            self.say(format!("Đã tạo {what} {name}"), true);
                        }
                        Err(e) => self.say(format!("Không tạo được: {e}"), false),
                    }
                }
            }
        });
        ui.label(RichText::new(hint).size(10.5).color(DIM));
        ui.add_space(4.0);
        let q = self.filter.trim().to_lowercase();
        egui::ScrollArea::vertical().id_salt("items").auto_shrink([false, false]).show(ui, |ui| {
            let mut last_source = String::new();
            for it in self.items.iter().filter(|i| q.is_empty() || i.name.to_lowercase().contains(&q) || i.description.to_lowercase().contains(&q)) {
                if it.source != last_source {
                    ui.add_space(6.0);
                    let c = if it.source == "user" { MIKU } else if it.source.starts_with("project") { BLUE } else { PURPLE };
                    ui.label(RichText::new(&it.source).strong().size(11.0).color(c));
                    last_source = it.source.clone();
                }
                Frame::new().fill(Color32::from_white_alpha(5)).corner_radius(6).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&it.name).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Finder").clicked() {
                                reveal(&it.path);
                            }
                            if ui.small_button("Mở").clicked() {
                                open_text(&it.path);
                            }
                        });
                    });
                    if !it.description.is_empty() {
                        let mut job = egui::text::LayoutJob::simple(it.description.clone(), egui::FontId::proportional(11.0), MUTED, ui.available_width());
                        job.wrap.max_rows = 2;
                        ui.label(job).on_hover_text(&it.description);
                    }
                });
                ui.add_space(2.0);
            }
        });
    }

    fn claude_settings(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        let path = claude_dir().join("settings.json");
        let local = claude_dir().join("settings.local.json");
        ui.horizontal(|ui| {
            ui.label(RichText::new("~/.claude/settings.json").strong().size(14.0));
            if ui.button("Mở trong editor").clicked() {
                open_text(&path);
            }
            if local.exists() && ui.button("settings.local.json").clicked() {
                open_text(&local);
            }
        });
        ui.label(RichText::new("Chỉ đọc ở đây để không làm hỏng file — sửa bằng editor. Miku không sửa file này; hook và statusline của Miku gắn qua --settings riêng.").size(10.5).color(DIM));
        ui.add_space(6.0);
        let Some(v) = read_json(&path) else {
            ui.label(RichText::new("Không đọc được settings.json").color(MUTED));
            return;
        };
        egui::ScrollArea::vertical().id_salt("cs").auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("cs-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                for key in ["model", "outputStyle", "theme", "defaultMode", "includeCoAuthoredBy", "cleanupPeriodDays"] {
                    if let Some(x) = v.get(key) {
                        ui.label(RichText::new(key).color(MUTED));
                        ui.label(RichText::new(x.to_string().trim_matches('"').to_string()).monospace());
                        ui.end_row();
                    }
                }
                if let Some(cmd) = v.get("statusLine").and_then(|s| s.get("command")).and_then(Value::as_str) {
                    ui.label(RichText::new("statusLine").color(MUTED));
                    ui.label(RichText::new(cmd).monospace().size(11.0));
                    ui.end_row();
                }
                if let Some(env) = v.get("env").and_then(Value::as_object) {
                    ui.label(RichText::new("env").color(MUTED));
                    ui.label(RichText::new(env.keys().cloned().collect::<Vec<_>>().join(", ")).monospace().size(11.0)).on_hover_text("Chỉ hiện tên biến, không hiện giá trị");
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            if let Some(p) = v.get("enabledPlugins").and_then(Value::as_object) {
                let on: Vec<&String> = p.iter().filter(|(_, x)| x.as_bool().unwrap_or(false)).map(|(k, _)| k).collect();
                egui::CollapsingHeader::new(format!("🧩 Plugin đang bật ({})", on.len())).id_salt("cs-plugins").show(ui, |ui| {
                    for k in on {
                        ui.label(RichText::new(k).monospace().size(11.0));
                    }
                });
            }
            if let Some(h) = v.get("hooks").and_then(Value::as_object) {
                egui::CollapsingHeader::new(format!("🪝 Hooks ({} sự kiện)", h.len())).id_salt("cs-hooks").show(ui, |ui| {
                    for (ev, arr) in h {
                        let cmds: Vec<String> = arr
                            .as_array()
                            .into_iter()
                            .flatten()
                            .flat_map(|m| m.get("hooks").and_then(Value::as_array).cloned().unwrap_or_default())
                            .filter_map(|x| x.get("command").and_then(Value::as_str).map(str::to_string))
                            .collect();
                        ui.label(RichText::new(format!("{ev} · {}", cmds.len())).strong().size(11.5));
                        for c in cmds {
                            ui.label(RichText::new(format!("   {c}")).monospace().size(10.5).color(MUTED));
                        }
                    }
                });
            }
            if let Some(perm) = v.get("permissions").and_then(Value::as_object) {
                for key in ["allow", "ask", "deny"] {
                    let items: Vec<String> = perm.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect();
                    if items.is_empty() {
                        continue;
                    }
                    egui::CollapsingHeader::new(format!("🔐 permissions.{key} ({})", items.len())).id_salt(("cs-perm", key)).show(ui, |ui| {
                        for it in items {
                            ui.label(RichText::new(it).monospace().size(10.5));
                        }
                    });
                }
            }
            ui.add_space(10.0);
            ui.label(RichText::new("Miku gắn thêm (chỉ cho session mở trong app)").strong());
            ui.label(RichText::new(collapse_home(&state.settings_path.to_string_lossy())).monospace().size(10.5).color(DIM));
        });
    }

    fn mcp(&mut self, ui: &mut egui::Ui, list: &[SessionInfo]) {
        let home_json = dirs::home_dir().unwrap_or_default().join(".claude.json");
        let root = read_json(&home_json).unwrap_or(Value::Null);
        let mut sections: Vec<(String, Option<PathBuf>, Vec<(String, String, String)>)> = Vec::new();
        let servers = |v: Option<&Value>| -> Vec<(String, String, String)> {
            v.and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .map(|(name, s)| {
                            let kind = s.get("type").and_then(Value::as_str).unwrap_or(if s.get("url").is_some() { "http" } else { "stdio" }).to_string();
                            let target = s
                                .get("url")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .or_else(|| {
                                    s.get("command").and_then(Value::as_str).map(|c| {
                                        let args: Vec<&str> = s.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                                        format!("{c} {}", args.join(" "))
                                    })
                                })
                                .unwrap_or_default();
                            (name.clone(), kind, target)
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        sections.push(("User (~/.claude.json)".into(), Some(home_json.clone()), servers(root.get("mcpServers"))));
        for (name, dir) in session_dirs(list) {
            let key = dir.to_string_lossy().to_string();
            let local = servers(root.get("projects").and_then(|p| p.get(&key)).and_then(|p| p.get("mcpServers")));
            if !local.is_empty() {
                sections.push((format!("Local — {name}"), None, local));
            }
            let mcp_file = dir.join(".mcp.json");
            if let Some(v) = read_json(&mcp_file) {
                sections.push((format!("Project — {name}/.mcp.json"), Some(mcp_file), servers(v.get("mcpServers"))));
            }
        }
        ui.label(RichText::new("MCP server").strong().size(14.0));
        ui.label(RichText::new("Chỉ hiện tên, loại và lệnh/URL — không hiện env hay header (có thể chứa token). Thêm server: claude mcp add …").size(10.5).color(DIM));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_salt("mcp").auto_shrink([false, false]).show(ui, |ui| {
            for (title, file, list) in sections {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{title} · {}", list.len())).strong().color(MIKU));
                    if let Some(f) = &file {
                        if ui.small_button("Finder").clicked() {
                            reveal(f);
                        }
                    }
                });
                if list.is_empty() {
                    ui.label(RichText::new("   (trống)").color(MUTED));
                }
                for (name, kind, target) in list {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new(name).strong());
                        ui.label(RichText::new(kind).size(10.5).color(PURPLE));
                        ui.add(egui::Label::new(RichText::new(target).monospace().size(10.5).color(MUTED)).truncate());
                    });
                }
                ui.add_space(8.0);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter() {
        let (n, d) = frontmatter("---\nname: my-skill\ndescription: \"Does things\"\n---\nbody");
        assert_eq!((n.as_deref(), d.as_deref()), (Some("my-skill"), Some("Does things")));
        let (n, d) = frontmatter("---\nname: x\ndescription: >\n  line one\n  line two\ntools: Read\n---\n");
        assert_eq!((n.as_deref(), d.as_deref()), (Some("x"), Some("line one line two")));
        assert_eq!(frontmatter("# no frontmatter"), (None, None));
    }

    #[test]
    fn plugin_name_skips_versions() {
        let p = Path::new("/h/.claude/plugins/cache/market/postman/1.2.0/skills");
        assert_eq!(plugin_name(p, "skills"), "postman");
    }
}

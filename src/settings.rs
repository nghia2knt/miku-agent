use crate::config::{collapse_home, expand_home, slug, ProjectConfig, ProjectGroup};
use crate::projects::hex;
use crate::sessions::{AppState, SessionInfo};
use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, RichText, Stroke};
use serde_json::Value;
use crate::theme;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;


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
    Language,
    Appearance,
}

const TABS: [(Tab, &str); 10] = [
    (Tab::Projects, "tab.projects"),
    (Tab::General, "tab.general"),
    (Tab::Appearance, "tab.appearance"),
    (Tab::Language, "tab.language"),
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
    lang_code: Option<String>,
    lang_draft: Option<LangDraft>,
    lang_filter: String,
    lang_missing: bool,
    new_code: String,
    new_lang_name: String,
    avatar_buf: Option<String>,
    cmds: Vec<crate::ui::Cmd>,
    avatar_tex: Option<(String, Option<egui::TextureHandle>)>,
    scale_buf: Option<f32>,
}

#[derive(Clone, PartialEq)]
struct LangDraft {
    code: String,
    file: crate::i18n::LangFile,
    orig: crate::i18n::LangFile,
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
            lang_code: None,
            lang_draft: None,
            lang_filter: String::new(),
            lang_missing: false,
            new_code: String::new(),
            new_lang_name: String::new(),
            avatar_buf: None,
            cmds: Vec::new(),
            avatar_tex: None,
            scale_buf: None,
        }
    }

    pub fn take_cmds(&mut self) -> Vec<crate::ui::Cmd> {
        std::mem::take(&mut self.cmds)
    }

    fn say(&mut self, msg: impl Into<String>, ok: bool) {
        self.flash = Some((msg.into(), ok, Instant::now()));
    }

    pub fn show(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>, list: &[SessionInfo]) {
        ui.horizontal_wrapped(|ui| {
            for (t, label) in TABS {
                let label = if label.contains('.') && !label.contains(' ') { tr!(label) } else { label.to_string() };
                if ui.selectable_label(self.tab == t, label).clicked() {
                    self.tab = t;
                    self.filter.clear();
                    self.new_name.clear();
                }
            }
            if let Some((msg, ok, at)) = &self.flash {
                if at.elapsed().as_secs() < 5 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(msg).color(if *ok { theme::accent() } else { theme::alert() }));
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
            Tab::Language => self.language(ui, state),
            Tab::Appearance => self.appearance(ui, state),
        }
        let preview = (self.tab == Tab::Appearance).then(|| self.draft.as_ref().map(|d| d.theme.clone())).flatten();
        crate::theme::set_preview(preview.as_ref());
    }

    fn draft(&mut self, state: &AppState) -> &mut ProjectConfig {
        self.draft.get_or_insert_with(|| state.config.lock().unwrap().project.clone())
    }

    fn save_bar(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        let current = state.config.lock().unwrap().project.clone();
        if let Some(d) = self.draft.as_mut() {
            d.language = current.language.clone();
            d.avatar_name = current.avatar_name.clone();
            d.avatar_image = current.avatar_image.clone();
            d.avatar_scale = current.avatar_scale;
            d.launch_at_login = current.launch_at_login;
            d.chat_terminal = current.chat_terminal;
        }
        let dirty = self.draft.as_ref().map(|d| *d != current).unwrap_or(false);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let save = egui::Button::new(RichText::new(tr!("set.save")).strong().color(theme::on_accent())).fill(if dirty { theme::accent() } else { Color32::from_gray(70) });
            if ui.add_enabled(dirty, save).clicked() {
                if let Some(d) = self.draft.clone() {
                    match state.save_project(d) {
                        Ok(()) => {
                            self.draft = Some(state.config.lock().unwrap().project.clone());
                            crate::theme::set(&state.config.lock().unwrap().project.theme);
                            self.say(tr!("set.saved_yaml"), true);
                        }
                        Err(e) => self.say(tr!("set.save_failed", e = e), false),
                    }
                }
            }
            if ui.add_enabled(dirty, egui::Button::new(tr!("set.revert"))).clicked() {
                self.draft = Some(current.clone());
            }
            if ui.button(tr!("set.open_yaml")).clicked() {
                if !state.project_path.exists() {
                    let _ = state.save_project(current.clone());
                }
                open_text(&state.project_path);
            }
            ui.label(RichText::new(collapse_home(&state.project_path.to_string_lossy())).size(10.5).color(theme::dim()));
            if dirty {
                ui.label(RichText::new(tr!("set.unsaved")).color(theme::waiting()));
            }
        });
    }

    fn projects(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        let (first_run, title) = {
            let c = state.config.lock().unwrap();
            (c.first_run, c.project.user_title.clone())
        };
        if first_run {
            Frame::new().fill(theme::accent().gamma_multiply(0.12)).stroke(Stroke::new(1.0, theme::accent())).corner_radius(10).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(crate::mood::address(&tr!("set.welcome"), &title)).strong().size(15.0).color(theme::accent()));
                ui.add_space(4.0);
                ui.label(tr!("set.welcome1"));
                ui.label(tr!("set.welcome2"));
                ui.label(RichText::new(tr!("set.welcome3")).color(theme::muted()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(tr!("set.add_folder")).strong()).clicked() {
                        self.add_folder(state);
                    }
                    if ui.button(tr!("set.later")).clicked() {
                        let d = self.draft(state).clone();
                        let _ = state.save_project(d);
                    }
                });
            });
            ui.add_space(8.0);
        }

        ui.label(RichText::new(tr!("set.groups")).strong().size(14.0));
        ui.label(RichText::new(tr!("set.groups_hint")).color(theme::muted()));
        ui.add_space(6.0);
        let mut remove = None;
        let mut swap = None;
        let mut browse = None;
        let n = self.draft(state).projects.len();
        egui::ScrollArea::vertical().id_salt("proj-list").max_height(ui.available_height() - 90.0).show(ui, |ui| {
            egui::Grid::new("proj-grid").num_columns(5).spacing([8.0, 6.0]).striped(true).show(ui, |ui| {
                ui.label(RichText::new(tr!("set.col_color")).color(theme::dim()));
                ui.label(RichText::new(tr!("set.col_name")).color(theme::dim()));
                ui.label(RichText::new(tr!("set.col_folder")).color(theme::dim()));
                ui.label(RichText::new(tr!("set.col_repo")).color(theme::dim()));
                ui.label("");
                ui.end_row();
                let draft = self.draft.as_mut().expect("draft");
                for (i, g) in draft.projects.iter_mut().enumerate() {
                    let mut c = hex(&g.color);
                    if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
                        g.color = color_hex(c);
                    }
                    ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(130.0).hint_text(tr!("set.group_name_hint")));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut g.root).desired_width(300.0).hint_text("~/code/team"));
                        if ui.small_button(tr!("set.browse")).clicked() {
                            browse = Some(i);
                        }
                    });
                    let root = PathBuf::from(expand_home(g.root.trim()));
                    if root.is_dir() {
                        let count = std::fs::read_dir(&root)
                            .map(|rd| rd.flatten().filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.')).count())
                            .unwrap_or(0);
                        ui.label(RichText::new(count.to_string()).color(theme::muted()));
                    } else {
                        ui.label(RichText::new(tr!("set.missing")).color(theme::waiting()));
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(i > 0, egui::Button::new("↑").small()).clicked() {
                            swap = Some((i, i - 1));
                        }
                        if ui.add_enabled(i + 1 < n, egui::Button::new("↓").small()).clicked() {
                            swap = Some((i, i + 1));
                        }
                        if ui.small_button(RichText::new("✕").color(theme::alert())).on_hover_text(tr!("set.remove_group")).clicked() {
                            remove = Some(i);
                        }
                    });
                    ui.end_row();
                }
            });
            if n == 0 {
                ui.label(RichText::new(tr!("set.no_groups")).color(theme::muted()));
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
            if let Some(dir) = rfd::FileDialog::new().set_title(tr!("set.pick_repo_dir")).pick_folder() {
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
            if ui.button(tr!("set.add_from_folder")).clicked() {
                self.add_folder(state);
            }
            if ui.button(tr!("set.add_row")).clicked() {
                let colors = ["#4f8cff", "#ff8a3d", "#b06bff", "#4cd28a", "#ff3b5c", "#39c5bb"];
                let d = self.draft(state);
                let color = colors[d.projects.len() % colors.len()].to_string();
                d.projects.push(ProjectGroup { color, ..Default::default() });
            }
        });
        self.save_bar(ui, state);
    }

    fn add_folder(&mut self, state: &Arc<AppState>) {
        let dir = rfd::FileDialog::new().set_title(tr!("set.pick_repo_dir")).pick_folder();
        crate::platform::activate();
        let Some(dir) = dir else { return };
        let colors = ["#4f8cff", "#ff8a3d", "#b06bff", "#4cd28a", "#ff3b5c", "#39c5bb"];
        let d = self.draft(state);
        let color = colors[d.projects.len() % colors.len()].to_string();
        let name = dir.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_else(|| tr!("set.default_group"));
        d.projects.push(ProjectGroup { key: slug(&name), name, root: collapse_home(&dir.to_string_lossy()), color });
    }

    fn general(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        self.instant_settings(ui, state);
        ui.add_space(12.0);
        ui.separator();
        ui.label(RichText::new(tr!("set.personal")).strong().size(14.0));
        ui.add_space(4.0);
        let mut pick_ws = false;
        egui::Grid::new("general-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            let d = self.draft(state);
            ui.label(tr!("set.title_label"));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut d.user_title).desired_width(120.0).hint_text(tr!("mood.you")));
                let preview = crate::mood::address(&tr!("set.title_preview"), &d.user_title);
                ui.label(RichText::new(tr!("set.example", text = preview)).italics().color(theme::muted()));
            });
            ui.end_row();
            ui.label(tr!("set.claude_cmd"));
            ui.vertical(|ui| {
                ui.add(egui::TextEdit::singleline(&mut d.claude_command).desired_width(360.0).font(egui::TextStyle::Monospace));
                ui.label(RichText::new(tr!("set.claude_cmd_hint")).size(10.5).color(theme::dim()));
            });
            ui.end_row();
            ui.label(tr!("set.workspace"));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut d.workspace).desired_width(300.0));
                if ui.small_button(tr!("set.browse")).clicked() {
                    pick_ws = true;
                }
            });
            ui.end_row();
        });
        if pick_ws {
            if let Some(dir) = rfd::FileDialog::new().set_title(tr!("set.workspace_pick")).pick_folder() {
                self.draft(state).workspace = collapse_home(&dir.to_string_lossy());
            }
            crate::platform::activate();
        }
        self.save_bar(ui, state);

        ui.add_space(12.0);
        ui.separator();
        ui.label(RichText::new(tr!("set.notifications")).strong().size(14.0));
        let (mut sound, mut notify) = {
            let c = state.config.lock().unwrap();
            (c.sound, c.notify)
        };
        let a = ui.checkbox(&mut sound, tr!("set.sound")).changed();
        let b = ui.checkbox(&mut notify, tr!("set.notify")).changed();
        if a || b {
            let mut c = state.config.lock().unwrap();
            c.sound = sound;
            c.notify = notify;
            drop(c);
            state.save_config();
        }
        ui.add_space(12.0);
        ui.separator();
        ui.label(RichText::new(tr!("set.files")).strong().size(14.0));
        let dir = crate::sessions::app_dir();
        for (label, p) in [
            (tr!("set.file_project"), state.project_path.clone()),
            (tr!("set.file_state"), state.config_path.clone()),
            (tr!("set.file_hooks"), state.settings_path.clone()),
            (tr!("set.file_lang"), crate::i18n::dir()),
        ] {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.label(RichText::new(collapse_home(&p.to_string_lossy())).size(10.5).color(theme::dim()));
                if p.exists() && ui.small_button(tr!("set.open")).clicked() {
                    if p.is_dir() {
                        let _ = std::process::Command::new("open").arg(&p).spawn();
                    } else {
                        open_text(&p);
                    }
                }
            });
        }
        if ui.button(tr!("set.open_data")).clicked() {
            let _ = std::process::Command::new("open").arg(&dir).spawn();
        }
    }

    fn apply_live(&mut self, state: &Arc<AppState>, f: impl Fn(&mut ProjectConfig)) -> Result<(), String> {
        let mut live = state.config.lock().unwrap().project.clone();
        f(&mut live);
        state.save_project(live)?;
        if let Some(d) = self.draft.as_mut() {
            f(d);
        }
        Ok(())
    }

    fn instant_settings(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        let live = state.config.lock().unwrap().project.clone();
        egui::Grid::new("instant-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label(tr!("set.language"));
            ui.vertical(|ui| {
                let langs = crate::i18n::languages();
                let current = langs.iter().find(|(c, _)| *c == live.language).map(|(c, n)| format!("{n} ({c})")).unwrap_or_else(|| live.language.clone());
                let mut chosen = None;
                egui::ComboBox::from_id_salt("ui-lang").selected_text(current).width(220.0).show_ui(ui, |ui| {
                    for (code, name) in &langs {
                        if ui.selectable_label(*code == live.language, format!("{name} ({code})")).clicked() {
                            chosen = Some(code.clone());
                        }
                    }
                });
                if let Some(code) = chosen.filter(|c| *c != live.language) {
                    match self.apply_live(state, |p| p.language = code.clone()) {
                        Ok(()) => crate::i18n::set_language(&code),
                        Err(e) => self.say(tr!("set.save_failed", e = e), false),
                    }
                }
                ui.label(RichText::new(tr!("set.language_hint")).size(10.5).color(theme::dim()));
            });
            ui.end_row();

            ui.label(tr!("set.system"));
            ui.vertical(|ui| {
                let mut on = live.launch_at_login;
                if ui.checkbox(&mut on, tr!("set.autostart")).changed() {
                    match crate::autostart::set(on) {
                        Ok(()) => match self.apply_live(state, |p| p.launch_at_login = on) {
                            Ok(()) => self.say(if on { tr!("set.autostart_on") } else { tr!("set.autostart_off") }, true),
                            Err(e) => self.say(tr!("set.save_failed", e = e), false),
                        },
                        Err(e) => self.say(tr!("set.autostart_failed", e = e), false),
                    }
                }
                ui.label(RichText::new(tr!("set.autostart_hint", path = collapse_home(&crate::autostart::plist_path().to_string_lossy()))).size(10.5).color(theme::dim()));
            });
            ui.end_row();

            ui.label(tr!("set.chat"));
            ui.vertical(|ui| {
                let mut on = live.chat_terminal;
                if ui.checkbox(&mut on, tr!("set.chat_terminal")).changed() {
                    match self.apply_live(state, |p| p.chat_terminal = on) {
                        Ok(()) => {
                            if on {
                                crate::ask::clear_all(state);
                            }
                            self.say(if on { tr!("set.chat_terminal_on") } else { tr!("set.chat_terminal_off") }, true);
                        }
                        Err(e) => self.say(tr!("set.save_failed", e = e), false),
                    }
                }
                ui.label(RichText::new(tr!("set.chat_terminal_hint")).size(10.5).color(theme::dim()));
            });
            ui.end_row();
        });
    }

    fn avatar_preview(&mut self, ui: &mut egui::Ui, image: &str) {
        if self.avatar_tex.as_ref().map(|(p, _)| p != image).unwrap_or(true) {
            let bytes = if image.trim().is_empty() { Some(include_bytes!("../assets/miku.png").to_vec()) } else { std::fs::read(expand_home(image)).ok() };
            let tex = bytes.and_then(|b| image::load_from_memory(&b).ok()).map(|img| {
                let img = img.thumbnail(160, 160).to_rgba8();
                let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                ui.ctx().load_texture("settings-avatar", color, egui::TextureOptions::LINEAR)
            });
            self.avatar_tex = Some((image.to_string(), tex));
        }
        let size = egui::Vec2::splat(96.0);
        match self.avatar_tex.as_ref().and_then(|(_, t)| t.clone()) {
            Some(tex) => {
                let ts = tex.resolution_vec2();
                let s = (size.x / ts.x).min(size.y / ts.y);
                ui.add(egui::Image::new(&tex).fit_to_exact_size(ts * s));
            }
            None => {
                ui.add_sized(size, egui::Label::new(RichText::new("⚠").size(28.0).color(theme::waiting())));
            }
        }
    }

    fn appearance(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        let live = state.config.lock().unwrap().project.clone();
        egui::ScrollArea::vertical().id_salt("appearance").auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new(tr!("app.avatar")).strong().size(14.0));
            ui.add_space(4.0);
            ui.horizontal_top(|ui| {
                Frame::new().fill(theme::glass()).stroke(Stroke::new(1.0, theme::accent().gamma_multiply(0.4))).corner_radius(10).inner_margin(Margin::same(8)).show(ui, |ui| {
                    self.avatar_preview(ui, &live.avatar_image);
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    egui::Grid::new("avatar-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                        ui.label(tr!("set.avatar_name"));
                        ui.vertical(|ui| {
                            let buf = self.avatar_buf.get_or_insert_with(|| live.avatar_name.clone());
                            let r = ui.add(egui::TextEdit::singleline(buf).desired_width(160.0).hint_text(crate::i18n::DEFAULT_AVATAR));
                            if r.changed() {
                                crate::i18n::set_avatar_name(buf);
                            }
                            if r.lost_focus() {
                                let name = buf.trim().to_string();
                                self.avatar_buf = None;
                                if name != live.avatar_name {
                                    if let Err(e) = self.apply_live(state, |p| p.avatar_name = name.clone()) {
                                        self.say(tr!("set.save_failed", e = e), false);
                                    }
                                }
                                let saved = state.config.lock().unwrap().project.avatar_name.clone();
                                crate::i18n::set_avatar_name(&saved);
                            }
                            ui.label(RichText::new(tr!("set.avatar_name_hint")).size(10.5).color(theme::dim()));
                        });
                        ui.end_row();
                        ui.label(tr!("app.avatar_image"));
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                if ui.button(tr!("app.choose_image")).clicked() {
                                    self.cmds.push(crate::ui::Cmd::ChangeAvatar);
                                }
                                if ui.add_enabled(!live.avatar_image.is_empty(), egui::Button::new(tr!("app.default_image"))).clicked() {
                                    self.cmds.push(crate::ui::Cmd::ResetAvatar);
                                }
                            });
                            let shown = if live.avatar_image.is_empty() { tr!("app.default_label") } else { live.avatar_image.clone() };
                            ui.label(RichText::new(shown).size(10.5).color(theme::dim()));
                        });
                        ui.end_row();

                        ui.label(tr!("app.size"));
                        ui.horizontal(|ui| {
                            let v = self.scale_buf.get_or_insert(live.avatar_scale as f32);
                            let r = ui.add(egui::Slider::new(v, 0.6..=1.6).step_by(0.05).custom_formatter(|x, _| format!("{:.0}%", x * 100.0)));
                            let value = *v;
                            if (r.drag_stopped() || (r.changed() && !r.dragged())) && (value as f64 - live.avatar_scale).abs() > 0.001 {
                                self.cmds.push(crate::ui::Cmd::Scale(value));
                            }
                            if !r.dragged() && !r.changed() {
                                self.scale_buf = None;
                            }
                            for (label, s) in [(tr!("tray.size_s"), 0.8f32), (tr!("tray.size_m"), 1.0), (tr!("tray.size_l"), 1.25)] {
                                if ui.selectable_label((live.avatar_scale as f32 - s).abs() < 0.01, label).clicked() {
                                    self.cmds.push(crate::ui::Cmd::Scale(s));
                                }
                            }
                        });
                        ui.end_row();
                    });
                });
            });

            ui.add_space(12.0);
            ui.separator();
            ui.label(RichText::new(tr!("app.theme")).strong().size(14.0));
            ui.label(RichText::new(tr!("app.preview_hint")).size(10.5).color(theme::dim()));
            ui.add_space(4.0);
            let mut pick = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("app.presets"));
                let current = self.draft(state).theme.clone();
                for (name, t) in crate::theme::presets() {
                    let sel = current.accent == t.accent && current.background == t.background && current.text == t.text;
                    let dot = theme::parse(&t.accent).unwrap_or(Color32::GRAY);
                    let b = egui::Button::new(RichText::new(format!("● {name}")).color(dot)).selected(sel);
                    if ui.add(b).clicked() {
                        pick = Some(t);
                    }
                }
            });
            if let Some(mut t) = pick {
                let d = self.draft(state);
                t.opacity = d.theme.opacity;
                d.theme = t;
            }
            ui.add_space(6.0);
            let d = self.draft(state);
            egui::Grid::new("theme-grid").num_columns(4).spacing([14.0, 8.0]).show(ui, |ui| {
                for (i, (key, value)) in d.theme.fields_mut().into_iter().enumerate() {
                    let mut c = theme::parse(value).unwrap_or(Color32::GRAY);
                    ui.horizontal(|ui| {
                        if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
                            *value = theme::to_hex(c);
                        }
                        ui.label(tr!(key));
                    });
                    ui.label(RichText::new(value.as_str()).monospace().size(10.5).color(theme::dim()));
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
                ui.end_row();
                ui.label(tr!("app.opacity"));
                let mut o = d.theme.opacity as u32;
                if ui.add(egui::Slider::new(&mut o, 40..=100).suffix("%")).changed() {
                    d.theme.opacity = o as u8;
                }
                ui.end_row();
            });
            ui.add_space(6.0);
            Frame::new().fill(theme::glass()).stroke(Stroke::new(1.0, theme::accent().gamma_multiply(0.3))).corner_radius(10).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_width(ui.available_width().min(520.0));
                ui.label(RichText::new(crate::i18n::avatar_name().to_uppercase()).strong().size(10.0).color(theme::accent()));
                for (c, label) in [
                    (theme::working(), crate::sessions::Status::Working.label()),
                    (theme::waiting(), crate::sessions::Status::NeedsInput.label()),
                    (theme::done(), crate::sessions::Status::Done.label()),
                    (theme::alert(), tr!("app.c.alert")),
                    (theme::special(), tr!("app.c.special")),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("●").color(c));
                        ui.label(RichText::new(label).color(c));
                        ui.label(RichText::new(tr!("detail.ready")).color(theme::muted()));
                        ui.label(RichText::new("src/main.rs:12").monospace().underline().color(theme::link()));
                    });
                }
                let b = egui::Button::new(RichText::new(tr!("card.new")).color(theme::on_accent())).fill(theme::accent());
                ui.add(b);
            });
            self.save_bar(ui, state);
        });
    }

    fn load_lang(code: &str) -> LangDraft {
        let mut file = crate::i18n::read_file(code).unwrap_or_default();
        if file.name.trim().is_empty() {
            file.name = crate::i18n::languages().into_iter().find(|(c, _)| c == code).map(|(_, n)| n).unwrap_or_else(|| code.to_string());
        }
        for key in crate::i18n::keys() {
            let has = file.strings.get(key).map(|v| !v.trim().is_empty()).unwrap_or(false);
            if !has {
                let fallback = if code == "en" { None } else { crate::i18n::builtin_value(code, key) };
                file.strings.insert(key.to_string(), fallback.unwrap_or(if code == "en" { crate::i18n::english(key) } else { "" }).to_string());
            }
        }
        LangDraft { code: code.to_string(), orig: file.clone(), file }
    }

    fn save_lang(&mut self, state: &Arc<AppState>) {
        let Some(d) = self.lang_draft.clone() else { return };
        let builtin = crate::i18n::is_builtin(&d.code);
        let strings = d
            .file
            .strings
            .iter()
            .filter(|(k, v)| {
                let base = if d.code == "en" { Some(crate::i18n::english(k)) } else { crate::i18n::builtin_value(&d.code, k) };
                !builtin || base != Some(v.as_str())
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let file = crate::i18n::LangFile { name: d.file.name.clone(), strings };
        match crate::i18n::save_file(&d.code, &file) {
            Ok(path) => {
                self.say(tr!("lang.saved", path = collapse_home(&path.to_string_lossy())), true);
                if let Some(x) = self.lang_draft.as_mut() {
                    x.orig = x.file.clone();
                }
                if state.config.lock().unwrap().project.language == d.code {
                    crate::i18n::reload();
                }
            }
            Err(e) => self.say(tr!("set.save_failed", e = e), false),
        }
    }

    fn language(&mut self, ui: &mut egui::Ui, state: &Arc<AppState>) {
        let active = state.config.lock().unwrap().project.language.clone();
        let code = self.lang_code.clone().unwrap_or_else(|| active.clone());
        if self.lang_draft.as_ref().map(|d| d.code != code).unwrap_or(true) {
            self.lang_draft = Some(Self::load_lang(&code));
        }
        let dirty = self.lang_draft.as_ref().map(|d| d.file != d.orig).unwrap_or(false);
        ui.label(RichText::new(tr!("lang.title")).strong().size(14.0));
        ui.label(RichText::new(tr!("lang.hint")).size(10.5).color(theme::dim()));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(tr!("lang.edit"));
            let langs = crate::i18n::languages();
            let current = langs.iter().find(|(c, _)| *c == code).map(|(c, n)| format!("{n} ({c})")).unwrap_or_else(|| code.clone());
            egui::ComboBox::from_id_salt("edit-lang").selected_text(current).width(200.0).show_ui(ui, |ui| {
                for (c, n) in &langs {
                    if ui.selectable_label(*c == code, format!("{n} ({c})")).clicked() && !dirty {
                        self.lang_code = Some(c.clone());
                    }
                }
            });
            if code == active {
                ui.label(RichText::new(tr!("lang.in_use")).color(theme::accent()));
            } else if ui.button(tr!("lang.use")).clicked() {
                match self.apply_live(state, |p| p.language = code.clone()) {
                    Ok(()) => crate::i18n::set_language(&code),
                    Err(e) => self.say(tr!("set.save_failed", e = e), false),
                }
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.new_code).hint_text(tr!("lang.new_code")).desired_width(90.0));
            ui.add(egui::TextEdit::singleline(&mut self.new_lang_name).hint_text(tr!("lang.new_name")).desired_width(140.0));
            if ui.add_enabled(!self.new_code.trim().is_empty() && !dirty, egui::Button::new(tr!("lang.add"))).clicked() {
                let c = self.new_code.trim().to_string();
                match crate::i18n::new_language(&c, &self.new_lang_name) {
                    Ok(_) => {
                        let name = if self.new_lang_name.trim().is_empty() { c.clone() } else { self.new_lang_name.trim().to_string() };
                        self.say(tr!("lang.added", name = name), true);
                        self.lang_code = Some(c);
                        self.lang_draft = None;
                        self.new_code.clear();
                        self.new_lang_name.clear();
                    }
                    Err(e) => self.say(e, false),
                }
            }
        });
        let Some(draft) = self.lang_draft.as_mut() else { return };
        let total = draft.file.strings.len();
        let done = draft.file.strings.values().filter(|v| !v.trim().is_empty()).count();
        let mut save = false;
        let mut revert = false;
        ui.horizontal(|ui| {
            ui.label(tr!("lang.name"));
            ui.add(egui::TextEdit::singleline(&mut draft.file.name).desired_width(140.0));
            ui.add(egui::TextEdit::singleline(&mut self.lang_filter).hint_text(tr!("lang.filter")).desired_width(200.0));
            ui.checkbox(&mut self.lang_missing, tr!("lang.missing_only"));
            ui.label(RichText::new(tr!("lang.progress", done = done, total = total)).color(theme::muted()));
        });
        ui.horizontal(|ui| {
            let b = egui::Button::new(RichText::new(tr!("set.save")).strong().color(theme::on_accent())).fill(if dirty { theme::accent() } else { Color32::from_gray(70) });
            save = ui.add_enabled(dirty, b).clicked();
            revert = ui.add_enabled(dirty, egui::Button::new(tr!("set.revert"))).clicked();
            let path = crate::i18n::file_path(&draft.code);
            if path.exists() && ui.button(tr!("set.open_yaml")).clicked() {
                open_text(&path);
            }
            if ui.button(tr!("lang.open_folder")).clicked() {
                let _ = std::fs::create_dir_all(crate::i18n::dir());
                let _ = std::process::Command::new("open").arg(crate::i18n::dir()).spawn();
            }
            ui.label(RichText::new(collapse_home(&path.to_string_lossy())).size(10.5).color(theme::dim()));
            if dirty {
                ui.label(RichText::new(tr!("set.unsaved")).color(theme::waiting()));
            }
        });
        ui.add_space(4.0);
        let q = self.lang_filter.trim().to_lowercase();
        let keys: Vec<&'static str> = crate::i18n::keys()
            .filter(|k| {
                let v = draft.file.strings.get(*k).map(String::as_str).unwrap_or("");
                (!self.lang_missing || v.trim().is_empty())
                    && (q.is_empty() || k.contains(&q) || crate::i18n::english(k).to_lowercase().contains(&q) || v.to_lowercase().contains(&q))
            })
            .collect();
        let row_h = 24.0;
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized([w * 0.22, 16.0], egui::Label::new(RichText::new(tr!("lang.col_key")).color(theme::dim())));
            ui.add_sized([w * 0.36, 16.0], egui::Label::new(RichText::new(tr!("lang.col_en")).color(theme::dim())));
            ui.label(RichText::new(tr!("lang.col_text")).color(theme::dim()));
        });
        egui::ScrollArea::vertical().id_salt("lang-rows").auto_shrink([false, false]).show_rows(ui, row_h, keys.len(), |ui, range| {
            for key in &keys[range] {
                let en = crate::i18n::english(key);
                ui.horizontal(|ui| {
                    ui.add_sized([w * 0.22, row_h - 4.0], egui::Label::new(RichText::new(*key).monospace().size(10.0).color(theme::dim())).truncate());
                    ui.add_sized([w * 0.36, row_h - 4.0], egui::Label::new(RichText::new(en.replace('\n', "⏎")).size(11.0).color(theme::muted())).truncate())
                        .on_hover_text(en);
                    let v = draft.file.strings.entry(key.to_string()).or_default();
                    ui.add(egui::TextEdit::singleline(v).hint_text(en.replace('\n', " ")).desired_width(f32::INFINITY));
                });
            }
        });
        if revert {
            draft.file = draft.orig.clone();
        }
        if save {
            self.save_lang(state);
        }
    }

    fn claude_md(&mut self, ui: &mut egui::Ui, list: &[SessionInfo]) {
        let global = claude_dir().join("CLAUDE.md");
        let mut targets: Vec<(String, PathBuf)> = vec![("Global — ~/.claude/CLAUDE.md".into(), global.clone())];
        for (name, dir) in session_dirs(list) {
            targets.push((tr!("md.project", name = name, file = "CLAUDE.md"), dir.join("CLAUDE.md")));
            let local = dir.join("CLAUDE.local.md");
            if local.exists() {
                targets.push((tr!("md.project", name = name, file = "CLAUDE.local.md"), local));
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
            let save = egui::Button::new(RichText::new(if self.md_exists { tr!("set.save") } else { tr!("md.create") }).strong().color(theme::on_accent()))
                .fill(if dirty || !self.md_exists { theme::accent() } else { Color32::from_gray(70) });
            if ui.add_enabled(dirty || !self.md_exists, save).clicked() {
                let res = target.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| std::fs::write(&target, &self.md_text));
                match res {
                    Ok(()) => {
                        self.md_orig = self.md_text.clone();
                        self.md_exists = true;
                        self.say(tr!("md.saved", path = collapse_home(&target.to_string_lossy())), true);
                    }
                    Err(e) => self.say(tr!("set.save_failed", e = e), false),
                }
            }
            if ui.button(tr!("md.reload")).clicked() {
                self.md_loaded = None;
            }
            if self.md_exists && ui.button(tr!("md.open_editor")).clicked() {
                open_text(&target);
            }
            if dirty {
                ui.label(RichText::new(tr!("md.unsaved")).color(theme::waiting()));
            } else if !self.md_exists {
                ui.label(RichText::new(tr!("md.no_file")).color(theme::muted()));
            }
        });
        ui.label(RichText::new(tr!("md.hint")).size(10.5).color(theme::dim()));
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("md-edit").auto_shrink([false, false]).show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.md_text)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(32)
                    .hint_text(tr!("md.placeholder")),
            );
        });
    }

    fn items(&mut self, ui: &mut egui::Ui, list: &[SessionInfo]) {
        if self.items_tab != Some(self.tab) {
            self.items = scan_kind(self.tab, &session_dirs(list));
            self.items_tab = Some(self.tab);
        }
        let (what, dir, hint) = match self.tab {
            Tab::Skills => ("skill", claude_dir().join("skills"), tr!("items.hint_skill")),
            Tab::Agents => ("agent", claude_dir().join("agents"), tr!("items.hint_agent")),
            _ => ("command", claude_dir().join("commands"), tr!("items.hint_command")),
        };
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(tr!("items.filter", what = what)).desired_width(220.0));
            let q = self.filter.trim().to_lowercase();
            let n = self.items.iter().filter(|i| q.is_empty() || i.name.to_lowercase().contains(&q) || i.description.to_lowercase().contains(&q)).count();
            ui.label(RichText::new(format!("{n}/{} {what}", self.items.len())).color(theme::muted()));
            if ui.button(tr!("items.rescan")).clicked() {
                self.items_tab = None;
            }
            if ui.button(tr!("items.folder")).clicked() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::process::Command::new("open").arg(&dir).spawn();
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text(tr!("items.new_hint", what = what)).desired_width(150.0));
            if ui.add_enabled(!self.new_name.trim().is_empty(), egui::Button::new(tr!("items.create", what = what))).clicked() {
                let name = slug(&self.new_name);
                let (path, body) = match self.tab {
                    Tab::Skills => (
                        dir.join(&name).join("SKILL.md"),
                        format!("---\nname: {name}\ndescription: {}\n---\n\n# {name}\n\n{}\n", tr!("items.tpl_skill_desc"), tr!("items.tpl_skill_body")),
                    ),
                    Tab::Agents => (
                        dir.join(format!("{name}.md")),
                        format!("---\nname: {name}\ndescription: {}\ntools: Read, Grep, Glob, Bash\n---\n\n{}\n", tr!("items.tpl_agent_desc"), tr!("items.tpl_agent_body")),
                    ),
                    _ => (dir.join(format!("{name}.md")), format!("---\ndescription: {}\n---\n\n{}\n", tr!("items.tpl_cmd_desc"), tr!("items.tpl_cmd_body"))),
                };
                if path.exists() {
                    self.say(tr!("items.exists", path = collapse_home(&path.to_string_lossy())), false);
                } else {
                    let res = path.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| std::fs::write(&path, body));
                    match res {
                        Ok(()) => {
                            open_text(&path);
                            self.new_name.clear();
                            self.items_tab = None;
                            self.say(tr!("items.created", what = what, name = name), true);
                        }
                        Err(e) => self.say(tr!("items.create_failed", e = e), false),
                    }
                }
            }
        });
        ui.label(RichText::new(hint).size(10.5).color(theme::dim()));
        ui.add_space(4.0);
        let q = self.filter.trim().to_lowercase();
        egui::ScrollArea::vertical().id_salt("items").auto_shrink([false, false]).show(ui, |ui| {
            let mut last_source = String::new();
            for it in self.items.iter().filter(|i| q.is_empty() || i.name.to_lowercase().contains(&q) || i.description.to_lowercase().contains(&q)) {
                if it.source != last_source {
                    ui.add_space(6.0);
                    let c = if it.source == "user" { theme::accent() } else if it.source.starts_with("project") { theme::working() } else { theme::special() };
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
                            if ui.small_button(tr!("set.open")).clicked() {
                                open_text(&it.path);
                            }
                        });
                    });
                    if !it.description.is_empty() {
                        let mut job = egui::text::LayoutJob::simple(it.description.clone(), egui::FontId::proportional(11.0), theme::muted(), ui.available_width());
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
            if ui.button(tr!("md.open_editor")).clicked() {
                open_text(&path);
            }
            if local.exists() && ui.button("settings.local.json").clicked() {
                open_text(&local);
            }
        });
        ui.label(RichText::new(tr!("cs.readonly")).size(10.5).color(theme::dim()));
        ui.add_space(6.0);
        let Some(v) = read_json(&path) else {
            ui.label(RichText::new(tr!("cs.unreadable")).color(theme::muted()));
            return;
        };
        egui::ScrollArea::vertical().id_salt("cs").auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("cs-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                for key in ["model", "outputStyle", "theme", "defaultMode", "includeCoAuthoredBy", "cleanupPeriodDays"] {
                    if let Some(x) = v.get(key) {
                        ui.label(RichText::new(key).color(theme::muted()));
                        ui.label(RichText::new(x.to_string().trim_matches('"').to_string()).monospace());
                        ui.end_row();
                    }
                }
                if let Some(cmd) = v.get("statusLine").and_then(|s| s.get("command")).and_then(Value::as_str) {
                    ui.label(RichText::new("statusLine").color(theme::muted()));
                    ui.label(RichText::new(cmd).monospace().size(11.0));
                    ui.end_row();
                }
                if let Some(env) = v.get("env").and_then(Value::as_object) {
                    ui.label(RichText::new("env").color(theme::muted()));
                    ui.label(RichText::new(env.keys().cloned().collect::<Vec<_>>().join(", ")).monospace().size(11.0)).on_hover_text(tr!("cs.env_tip"));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            if let Some(p) = v.get("enabledPlugins").and_then(Value::as_object) {
                let on: Vec<&String> = p.iter().filter(|(_, x)| x.as_bool().unwrap_or(false)).map(|(k, _)| k).collect();
                egui::CollapsingHeader::new(tr!("cs.plugins", n = on.len())).id_salt("cs-plugins").show(ui, |ui| {
                    for k in on {
                        ui.label(RichText::new(k).monospace().size(11.0));
                    }
                });
            }
            if let Some(h) = v.get("hooks").and_then(Value::as_object) {
                egui::CollapsingHeader::new(tr!("cs.hooks", n = h.len())).id_salt("cs-hooks").show(ui, |ui| {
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
                            ui.label(RichText::new(format!("   {c}")).monospace().size(10.5).color(theme::muted()));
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
            ui.label(RichText::new(tr!("cs.avatar")).strong());
            ui.label(RichText::new(collapse_home(&state.settings_path.to_string_lossy())).monospace().size(10.5).color(theme::dim()));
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
        ui.label(RichText::new(tr!("mcp.hint")).size(10.5).color(theme::dim()));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_salt("mcp").auto_shrink([false, false]).show(ui, |ui| {
            for (title, file, list) in sections {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{title} · {}", list.len())).strong().color(theme::accent()));
                    if let Some(f) = &file {
                        if ui.small_button("Finder").clicked() {
                            reveal(f);
                        }
                    }
                });
                if list.is_empty() {
                    ui.label(RichText::new(tr!("mcp.empty")).color(theme::muted()));
                }
                for (name, kind, target) in list {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new(name).strong());
                        ui.label(RichText::new(kind).size(10.5).color(theme::special()));
                        ui.add(egui::Label::new(RichText::new(target).monospace().size(10.5).color(theme::muted())).truncate());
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

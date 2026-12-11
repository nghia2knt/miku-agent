use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const PROJECT_FILE: &str = "config-project.yaml";

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug, Default)]
pub struct ProjectGroup {
    pub key: String,
    pub name: String,
    pub root: String,
    pub color: String,
}

impl ProjectGroup {
    pub fn root_path(&self) -> PathBuf {
        PathBuf::from(expand_home(&self.root))
    }
}

pub fn expand_home(p: &str) -> String {
    match (p.strip_prefix('~'), dirs::home_dir()) {
        (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", h.to_string_lossy()),
        _ => p.to_string(),
    }
}

pub fn collapse_home(p: &str) -> String {
    match dirs::home_dir() {
        Some(h) => {
            let h = h.to_string_lossy().to_string();
            match p.strip_prefix(&h) {
                Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
                _ => p.to_string(),
            }
        }
        None => p.to_string(),
    }
}

pub fn slug(name: &str) -> String {
    let s: String = name.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() {
        "group".into()
    } else {
        s
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct ProjectConfig {
    pub language: String,
    pub avatar_name: String,
    pub avatar_image: String,
    pub avatar_scale: f64,
    pub theme: crate::theme::Theme,
    pub launch_at_login: bool,
    pub chat_terminal: bool,
    pub user_title: String,
    pub claude_command: String,
    pub workspace: String,
    pub projects: Vec<ProjectGroup>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            language: crate::i18n::DEFAULT.into(),
            avatar_name: crate::i18n::DEFAULT_AVATAR.into(),
            avatar_image: String::new(),
            avatar_scale: 1.0,
            theme: crate::theme::Theme::default(),
            launch_at_login: true,
            chat_terminal: false,
            user_title: String::new(),
            claude_command: "claude".into(), workspace: "~/.miku-agent/workspace".into(), projects: Vec::new(),
        }
    }
}

impl ProjectConfig {
    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_yaml::from_str(&text).ok()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let body = serde_yaml::to_string(self).map_err(|e| e.to_string())?;
        let header = "# Ani Agent — personal config (language, avatar name, projects, claude command).\n# Edit in the app: main window → ⚙ Settings.\n";
        std::fs::write(path, format!("{header}{body}")).map_err(|e| e.to_string())
    }

    pub fn normalized(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.projects.retain(|g| !g.name.trim().is_empty() && !g.root.trim().is_empty());
        for g in &mut self.projects {
            g.name = g.name.trim().to_string();
            g.root = collapse_home(g.root.trim());
            let base = if g.key.trim().is_empty() { slug(&g.name) } else { slug(&g.key) };
            let mut key = base.clone();
            let mut n = 2;
            while matches!(key.as_str(), "recent" | "free") || !seen.insert(key.clone()) {
                key = format!("{base}-{n}");
                n += 1;
            }
            g.key = key;
            if !g.color.starts_with('#') || g.color.len() != 7 {
                g.color = "#39c5bb".into();
            }
        }
        self.user_title = self.user_title.trim().to_string();
        self.language = self.language.trim().to_string();
        if !crate::i18n::valid_code(&self.language) {
            self.language = crate::i18n::DEFAULT.into();
        }
        self.avatar_name = self.avatar_name.trim().to_string();
        if self.avatar_name.is_empty() {
            self.avatar_name = crate::i18n::DEFAULT_AVATAR.into();
        }
        self.avatar_image = collapse_home(self.avatar_image.trim());
        self.avatar_scale = if self.avatar_scale.is_finite() && self.avatar_scale > 0.0 { self.avatar_scale.clamp(0.5, 2.0) } else { 1.0 };
        self.theme = self.theme.normalized();
        if self.claude_command.trim().is_empty() {
            self.claude_command = "claude".into();
        }
        self
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(skip_serializing)]
    pub avatar_path: Option<String>,
    pub avatar_right: Option<f64>,
    pub avatar_bottom: Option<f64>,
    #[serde(skip_serializing)]
    pub avatar_scale: f64,
    pub sound: bool,
    pub notify: bool,
    pub recent_dirs: Vec<String>,
    #[serde(skip)]
    pub project: ProjectConfig,
    #[serde(skip)]
    pub first_run: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            avatar_path: None,
            avatar_right: None,
            avatar_bottom: None,
            avatar_scale: 1.0,
            sound: true,
            notify: true,
            recent_dirs: Vec::new(),
            project: ProjectConfig::default(),
            first_run: false,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Legacy {
    claude_command: Option<String>,
    projects: Option<Vec<ProjectGroup>>,
}

impl Config {
    pub fn load(path: &Path, project_path: &Path) -> Self {
        let text = std::fs::read_to_string(path).ok();
        let mut cfg: Config = text.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        match ProjectConfig::load(project_path) {
            Some(p) => {
                cfg.project = p.normalized();
                let raw = std::fs::read_to_string(project_path).unwrap_or_default();
                if !raw.lines().any(|l| l.starts_with("avatar_scale:")) {
                    cfg.migrate_avatar();
                    let _ = cfg.project.save(project_path);
                    cfg.save(path);
                }
            }
            None => {
                let legacy: Legacy = text.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
                if legacy.projects.is_some() || legacy.claude_command.is_some() {
                    let mut p = ProjectConfig::default();
                    if let Some(c) = legacy.claude_command {
                        p.claude_command = c;
                    }
                    p.projects = legacy.projects.unwrap_or_default();
                    cfg.project = p.normalized();
                    cfg.migrate_avatar();
                    let _ = cfg.project.save(project_path);
                    cfg.save(path);
                } else {
                    cfg.first_run = true;
                }
            }
        }
        cfg
    }

    fn migrate_avatar(&mut self) {
        self.project.avatar_image = self.avatar_path.take().map(|p| collapse_home(&p)).unwrap_or_default();
        self.project.avatar_scale = self.avatar_scale;
        self.project = self.project.clone().normalized();
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, s);
        }
    }

    pub fn push_recent_dir(&mut self, dir: &str) {
        self.recent_dirs.retain(|d| d != dir);
        self.recent_dirs.insert(0, dir.to_string());
        self.recent_dirs.truncate(8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_groups() {
        let p = ProjectConfig {
            projects: vec![
                ProjectGroup { key: String::new(), name: " Team API ".into(), root: "/tmp".into(), color: "red".into() },
                ProjectGroup { key: String::new(), name: "team api".into(), root: "/tmp".into(), color: "#112233".into() },
                ProjectGroup { key: String::new(), name: "".into(), root: "/tmp".into(), color: String::new() },
                ProjectGroup { key: "free".into(), name: "Free".into(), root: "/tmp".into(), color: String::new() },
            ],
            ..Default::default()
        }
        .normalized();
        let keys: Vec<_> = p.projects.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["team-api", "team-api-2", "free-2"]);
        assert_eq!(p.projects[0].color, "#39c5bb");
        assert_eq!(p.projects[0].name, "Team API");
    }

    #[test]
    fn first_run_and_legacy_migration() {
        let dir = std::env::temp_dir().join(format!("miku-cfg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (json, yaml) = (dir.join("config.json"), dir.join(PROJECT_FILE));
        assert!(Config::load(&json, &yaml).first_run);

        std::fs::write(&json, r##"{"sound":false,"avatar_scale":1.25,"avatar_path":"/tmp/a.png","claude_command":"claude --model opus","projects":[{"key":"t","name":"T","root":"/tmp","color":"#010203"}]}"##).unwrap();
        let c = Config::load(&json, &yaml);
        assert!(!c.first_run && !c.sound);
        assert_eq!(c.project.claude_command, "claude --model opus");
        assert_eq!(c.project.projects.len(), 1);
        assert_eq!(c.project.avatar_scale, 1.25);
        assert_eq!(c.project.avatar_image, "/tmp/a.png");
        assert!(!std::fs::read_to_string(&json).unwrap().contains("avatar_path"));
        assert!(yaml.exists());
        assert!(!std::fs::read_to_string(&json).unwrap().contains("projects"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn yaml_roundtrip() {
        let dir = std::env::temp_dir().join(format!("miku-cfg-{}", uuid::Uuid::new_v4()));
        let path = dir.join(PROJECT_FILE);
        let p = ProjectConfig { projects: vec![ProjectGroup { key: "a".into(), name: "A".into(), root: "~/code".into(), color: "#123456".into() }], ..Default::default() };
        p.save(&path).unwrap();
        assert_eq!(ProjectConfig::load(&path), Some(p));
        let _ = std::fs::remove_dir_all(dir);
    }
}

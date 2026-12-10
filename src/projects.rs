use crate::sessions::AppState;
use eframe::egui::Color32;

pub type Group = (String, String, String, Color32, Vec<(String, String)>);

pub fn hex(c: &str) -> Color32 {
    let c = c.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(c.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255);
    Color32::from_rgb(p(0), p(2), p(4))
}

pub fn list(state: &AppState) -> Vec<Group> {
    let groups = state.config.lock().unwrap().project.projects.clone();
    groups
        .into_iter()
        .filter(|g| g.root_path().is_dir())
        .map(|g| {
            let root = g.root_path();
            let mut repos: Vec<(std::time::SystemTime, String, String)> = std::fs::read_dir(&root)
                .map(|rd| {
                    rd.flatten()
                        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                        .map(|e| {
                            let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                            (t, e.file_name().to_string_lossy().to_string(), e.path().to_string_lossy().to_string())
                        })
                        .collect()
                })
                .unwrap_or_default();
            repos.sort_by(|a, b| b.0.cmp(&a.0));
            (g.key, g.name, root.to_string_lossy().to_string(), hex(&g.color), repos.into_iter().map(|r| (r.1, r.2)).collect())
        })
        .collect()
}

pub fn workspace(state: &AppState) -> Result<String, String> {
    let raw = state.config.lock().unwrap().project.workspace.clone();
    let raw = if raw.trim().is_empty() { "~/.miku-agent/workspace".to_string() } else { raw };
    let dir = std::path::PathBuf::from(crate::config::expand_home(raw.trim()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().to_string())
}

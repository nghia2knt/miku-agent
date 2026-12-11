use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub path: PathBuf,
    pub line: Option<u32>,
    pub col: Option<u32>,
}

impl Target {
    pub fn label(&self) -> String {
        let mut s = crate::config::collapse_home(&self.path.to_string_lossy());
        if let Some(l) = self.line {
            s += &format!(":{l}");
        }
        s
    }
}

static CACHE: LazyLock<Mutex<HashMap<(String, String), Option<PathBuf>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

const DELIMS: &[char] = &['(', ')', '[', ']', '{', '}', '<', '>', '"', '\'', ',', ';', '|', '`', '*'];

fn split_location(token: &str) -> (&str, Option<u32>, Option<u32>) {
    let num = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0);
    if let Some((a, c)) = token.rsplit_once(':') {
        if let Some(cn) = num(c) {
            if let Some((p, l)) = a.rsplit_once(':') {
                if let Some(ln) = num(l) {
                    return (p, Some(ln), Some(cn));
                }
            }
            return (a, Some(cn), None);
        }
    }
    (token, None, None)
}

fn plausible(p: &str) -> bool {
    if p.len() < 2 || p.contains("://") || p.starts_with("//") || p.chars().all(|c| c == '/' || c == '.' || c == '~') {
        return false;
    }
    if p.starts_with('/') || p.starts_with("~/") || p.starts_with("./") || p.starts_with("../") || p.contains('/') {
        return true;
    }
    match p.rsplit_once('.') {
        Some((stem, ext)) => !stem.is_empty() && (1..=10).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) && !ext.chars().all(|c| c.is_ascii_digit()),
        None => false,
    }
}

fn resolve(raw: &str, cwd: &str) -> Option<PathBuf> {
    let key = (cwd.to_string(), raw.to_string());
    if let Some(hit) = CACHE.lock().unwrap().get(&key) {
        return hit.clone();
    }
    let path = if let Some(rest) = raw.strip_prefix("~/") {
        dirs::home_dir().map(|h| h.join(rest))
    } else if raw.starts_with('/') {
        Some(PathBuf::from(raw))
    } else if cwd.is_empty() {
        None
    } else {
        Some(Path::new(cwd).join(raw))
    };
    let found = path.filter(|p| p.exists());
    let mut cache = CACHE.lock().unwrap();
    if cache.len() > 20_000 {
        cache.clear();
    }
    cache.insert(key, found.clone());
    found
}

pub fn find(text: &str, cwd: &str) -> Vec<(Range<usize>, Target)> {
    let mut out = Vec::new();
    let mut start = None;
    let flush = |s: usize, e: usize, out: &mut Vec<(Range<usize>, Target)>| {
        let token = &text[s..e];
        let trimmed = token.trim_end_matches(|c: char| matches!(c, '.' | ':' | '!' | '?'));
        let (p, line, col) = split_location(trimmed);
        if !plausible(p) {
            return;
        }
        if let Some(path) = resolve(p, cwd) {
            out.push((s..s + trimmed.len(), Target { path, line, col }));
        }
    };
    for (i, c) in text.char_indices() {
        let sep = c.is_whitespace() || DELIMS.contains(&c);
        match (sep, start) {
            (true, Some(s)) => {
                flush(s, i, &mut out);
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(s) = start {
        flush(s, text.len(), &mut out);
    }
    out
}

fn encode(p: &str) -> String {
    p.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn vscode_url(t: &Target) -> String {
    let mut url = format!("vscode://file{}", encode(&t.path.to_string_lossy()));
    if let Some(l) = t.line {
        url += &format!(":{l}");
        if let Some(c) = t.col {
            url += &format!(":{c}");
        }
    }
    url
}

pub fn open(t: &Target) -> Result<(), String> {
    if t.path.is_dir() {
        return open_folder(&t.path);
    }
    std::process::Command::new("open").arg(vscode_url(t)).spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub fn open_folder(dir: &Path) -> Result<(), String> {
    let status = std::process::Command::new("open").args(["-b", "com.microsoft.VSCode"]).arg(dir).status().map_err(|e| e.to_string())?;
    if status.success() {
        return Ok(());
    }
    let url = format!("vscode://file{}", encode(&dir.to_string_lossy()));
    std::process::Command::new("open").arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_existing_paths_with_lines() {
        let dir = std::env::temp_dir().join(format!("ani-links-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        std::fs::write(dir.join("Cargo.toml"), "").unwrap();
        let cwd = dir.to_string_lossy().to_string();
        let text = "See `src/main.rs:12:3`, then Cargo.toml. Not src/nope.rs or https://x.dev/a.rs or v1.2";
        let found = find(text, &cwd);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(&text[found[0].0.clone()], "src/main.rs:12:3");
        assert_eq!(found[0].1.line, Some(12));
        assert_eq!(found[0].1.col, Some(3));
        assert_eq!(&text[found[1].0.clone()], "Cargo.toml");
        let abs = format!("open {}/src/main.rs:7 now", cwd);
        let f = find(&abs, "");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].1.line, Some(7));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn url_encodes_path() {
        let t = Target { path: PathBuf::from("/a b/ü.rs"), line: Some(3), col: None };
        assert_eq!(vscode_url(&t), "vscode://file/a%20b/%C3%BC.rs:3");
    }
}

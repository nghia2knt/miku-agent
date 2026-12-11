use std::path::{Path, PathBuf};

const LABEL: &str = "dev.mikuagent.desktop.login";

pub fn plist_path() -> PathBuf {
    dirs::home_dir().unwrap_or_default().join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

fn bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|p| p.extension().map(|e| e == "app").unwrap_or(false)).map(Path::to_path_buf)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn plist(args: &[String]) -> String {
    let items: String = args.iter().map(|a| format!("    <string>{}</string>\n", xml_escape(a))).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>{LABEL}</string>\n  <key>ProgramArguments</key>\n  <array>\n{items}  </array>\n  <key>RunAtLoad</key><true/>\n  <key>ProcessType</key><string>Interactive</string>\n</dict>\n</plist>\n"
    )
}

fn program() -> Result<Vec<String>, String> {
    if let Some(app) = bundle_path() {
        return Ok(vec!["/usr/bin/open".into(), "-a".into(), app.to_string_lossy().to_string()]);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(vec![exe.to_string_lossy().to_string()])
}

pub fn set(enabled: bool) -> Result<(), String> {
    let path = plist_path();
    if !enabled {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let body = plist(&program()?);
    if std::fs::read_to_string(&path).ok().as_deref() == Some(body.as_str()) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, body).map_err(|e| e.to_string())
}

pub fn sync(enabled: bool) {
    if bundle_path().is_none() {
        return;
    }
    if let Err(e) = set(enabled) {
        eprintln!("cannot update login item: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_escapes_arguments() {
        let p = plist(&["/usr/bin/open".into(), "-a".into(), "/Applications/A & B.app".into()]);
        assert!(p.contains("<string>/Applications/A &amp; B.app</string>"));
        assert!(p.contains("<key>RunAtLoad</key><true/>"));
    }
}

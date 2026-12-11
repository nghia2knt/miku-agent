use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct Limit {
    pub pct: f64,
    pub resets_at: Option<i64>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct PlanUsage {
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
    pub updated_at: i64,
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().trim_end_matches('%').parse().ok()))
}

fn epoch_secs(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_f64() {
        return Some(if n > 1e12 { (n / 1000.0) as i64 } else { n as i64 });
    }
    let s = v.as_str()?;
    s.parse::<i64>()
        .ok()
        .or_else(|| chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp()))
}

fn limit(v: Option<&Value>) -> Option<Limit> {
    let v = v?;
    let pct = ["used_percentage", "utilization", "percent", "used_percent"].iter().find_map(|k| v.get(*k).and_then(num))?;
    let pct = if pct <= 1.0 && v.get("utilization").is_some() && v.get("used_percentage").is_none() { pct * 100.0 } else { pct };
    let resets_at = ["resets_at", "reset_at", "resetsAt"].iter().find_map(|k| v.get(*k).and_then(epoch_secs));
    Some(Limit { pct: pct.clamp(0.0, 100.0), resets_at })
}

pub fn parse(statusline: &Value, now_ms: i64) -> Option<PlanUsage> {
    let rl = statusline.get("rate_limits")?;
    let five_hour = limit(rl.get("five_hour"));
    let seven_day = limit(rl.get("seven_day"));
    if five_hour.is_none() && seven_day.is_none() {
        return None;
    }
    Some(PlanUsage { five_hour, seven_day, updated_at: now_ms })
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("plan-usage.json")
}

pub fn load(dir: &Path) -> Option<PlanUsage> {
    serde_json::from_str(&std::fs::read_to_string(path(dir)).ok()?).ok()
}

pub fn save(dir: &Path, p: &PlanUsage) {
    if let Ok(s) = serde_json::to_string(p) {
        let _ = std::fs::write(path(dir), s);
    }
}

pub fn user_statusline() -> Option<String> {
    let file = dirs::home_dir()?.join(".claude/settings.json");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    let cmd = v.get("statusLine")?.get("command")?.as_str()?.trim().to_string();
    (!cmd.is_empty()).then_some(cmd)
}

pub fn context_used(payload: &serde_json::Value) -> Option<u8> {
    let cw = payload.get("context_window")?;
    let remaining = cw.get("remaining_percentage").and_then(serde_json::Value::as_f64)?;
    let total = cw.get("total_tokens").and_then(serde_json::Value::as_f64).unwrap_or(1_000_000.0);
    let acw = std::env::var("CLAUDE_CODE_AUTO_COMPACT_WINDOW").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let buffer = if acw > 0.0 { ((1.0 - acw / total) * 100.0).clamp(0.0, 100.0) } else { 16.5 };
    let usable = (((remaining - buffer) / (100.0 - buffer)) * 100.0).max(0.0);
    Some((100.0 - usable).round().clamp(0.0, 100.0) as u8)
}

pub fn write_script(dir: &Path) -> std::io::Result<PathBuf> {
    let forward = user_statusline().map(|c| format!("printf '%s' \"$in\" | {{ {c}\n}}\n")).unwrap_or_default();
    let script = format!(
        "#!/bin/sh\n\
         in=$(cat)\n\
         if [ -n \"$MIKU_AGENT_PORT\" ]; then\n\
         \tprintf '%s' \"$in\" | curl -s -m 2 -o /dev/null -X POST -H \"X-Miku-Token: $MIKU_AGENT_TOKEN\" \
         -H 'Content-Type: application/json' --data-binary @- \
         \"http://127.0.0.1:$MIKU_AGENT_PORT/hook?sid=$MIKU_AGENT_SID&ev=StatusLine\" >/dev/null 2>&1 &\n\
         fi\n\
         {forward}"
    );
    let p = dir.join("statusline.sh");
    std::fs::create_dir_all(dir)?;
    std::fs::write(&p, script)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn context_used_matches_gsd_meter() {
        assert_eq!(context_used(&json!({"context_window": {"remaining_percentage": 100.0}})), Some(0));
        assert_eq!(context_used(&json!({"context_window": {"remaining_percentage": 16.5}})), Some(100));
        assert_eq!(context_used(&json!({"context_window": {"remaining_percentage": 58.25}})), Some(50));
        assert_eq!(context_used(&json!({})), None);
    }

    #[test]
    fn parses_rate_limits() {
        let v = json!({
            "rate_limits": {
                "five_hour": { "used_percentage": 42.5, "resets_at": 1765360800 },
                "seven_day": { "used_percentage": 18, "resets_at": "2026-12-14T02:00:00Z" }
            }
        });
        let p = parse(&v, 1).unwrap();
        assert_eq!(p.five_hour, Some(Limit { pct: 42.5, resets_at: Some(1765360800) }));
        assert_eq!(p.seven_day.unwrap().pct, 18.0);
        assert!(p.seven_day.unwrap().resets_at.is_some());
        assert!(parse(&json!({ "model": {} }), 1).is_none());
    }
}

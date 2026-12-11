use crate::sessions::{SessionInfo, Status};
use crate::i18n::{options, t};
use crate::transcript::shorten;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mood {
    Chill,
    Busy,
    Waiting,
    Happy,
    Sleepy,
}

pub struct Line {
    pub text: String,
    pub mood: Mood,
    pub target: Option<String>,
}

const ROTATE_SECS: i64 = 30;

fn task(s: &SessionInfo) -> String {
    let raw = s.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| s.name.clone());
    shorten(&raw.replace(['-', '_'], " "), 26)
}

fn join(names: &[String]) -> String {
    let and = format!(" {} ", t("mood.and").trim());
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a}{and}{b}"),
        [rest @ .., last] => format!("{}{and}{last}", rest.join(", ")),
    }
}

fn doing(s: &SessionInfo) -> String {
    let a = s.activity.as_deref().unwrap_or("");
    let tool = a.split(':').next().unwrap_or("").trim();
    let key = match tool {
        "Bash" => "mood.doing.bash",
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => "mood.doing.edit",
        "Read" => "mood.doing.read",
        "Grep" | "Glob" => "mood.doing.search",
        "WebFetch" | "WebSearch" => "mood.doing.web",
        "⚡ Skill" => "mood.doing.skill",
        "🤖 Agent" => "mood.doing.agent",
        "📝 Todo" => "mood.doing.todo",
        t if t.contains("jira") || t.contains("Jira") => "mood.doing.ticket",
        t if t.contains(" · ") => "mood.doing.tool",
        _ => "mood.doing.think",
    };
    t(key)
}

fn bare(text: &str, title: &str) -> String {
    let mut out = text.trim_end_matches(|c: char| !c.is_alphanumeric()).to_string();
    for tail in options("mood.tails") {
        let tail = address(&tail, title);
        if let Some(x) = out.strip_suffix(tail.as_str()) {
            out = x.to_string();
            break;
        }
    }
    out
}

fn mins(ms: i64) -> i64 {
    ms / 60_000
}

fn choose(seed: u64, options: &[String]) -> String {
    if options.is_empty() {
        return String::new();
    }
    options[(seed % options.len() as u64) as usize].clone()
}

fn fill(t: impl AsRef<str>, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(t.as_ref().to_string(), |acc, (k, v)| acc.replace(k, v))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub fn title_or_default(title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        t("mood.you")
    } else {
        title.to_string()
    }
}

pub fn address(text: &str, title: &str) -> String {
    let title = title_or_default(title);
    text.replace("{You}", &capitalize(&title)).replace("{you}", &title)
}

pub fn compose(list: &[SessionInfo], now_ms: i64, hour: u32, title: &str) -> Line {
    let title = title_or_default(title);
    let pick = |seed: u64, key: &str| address(&choose(seed, &options(key)), &title);
    let mut h = DefaultHasher::new();
    for s in list {
        (s.slot, s.status as u8, s.unseen).hash(&mut h);
    }
    (now_ms / 1000 / ROTATE_SECS).hash(&mut h);
    let seed = h.finish();

    let waiting: Vec<&SessionInfo> = list.iter().filter(|s| s.status == Status::NeedsInput).collect();
    let working: Vec<&SessionInfo> = list.iter().filter(|s| matches!(s.status, Status::Working | Status::Starting)).collect();
    let done: Vec<&SessionInfo> = list.iter().filter(|s| s.status == Status::Done).collect();
    let fresh: Vec<&SessionInfo> = done.iter().copied().filter(|s| s.unseen).collect();
    let names = |v: &[&SessionInfo]| v.iter().map(|s| task(s)).collect::<Vec<_>>();

    if list.is_empty() {
        let key = match hour {
            0..=4 => "mood.idle.night",
            5..=10 => "mood.idle.morning",
            11..=13 => "mood.idle.noon",
            18..=23 => "mood.idle.evening",
            _ => "mood.idle.day",
        };
        let mood = if hour <= 4 { Mood::Sleepy } else { Mood::Chill };
        return Line { text: pick(seed, key), mood, target: None };
    }

    if !waiting.is_empty() {
        let w = names(&waiting);
        let first = waiting[0];
        let text = if waiting.len() > 1 {
            fill(pick(seed, "mood.wait.many"), &[("{n}", &waiting.len().to_string()), ("{all}", &join(&w))])
        } else {
            let mut text = fill(pick(seed, "mood.wait.one"), &[("{x}", &w[0])]);
            if !working.is_empty() {
                let key = if working.len() > 1 { "mood.wait.also_many" } else { "mood.wait.also_one" };
                text = bare(&text, &title) + &fill(pick(seed >> 3, key), &[("{y}", &join(&names(&working)))]);
            }
            text
        };
        return Line { text, mood: Mood::Waiting, target: Some(first.id.clone()) };
    }

    if !working.is_empty() {
        let lead = working.iter().max_by_key(|s| s.turn_started_at.map(|t| now_ms - t).unwrap_or(0)).copied().unwrap_or(working[0]);
        let x = task(lead);
        let act = doing(lead);
        let elapsed = lead.turn_started_at.map(|t| mins(now_ms - t)).unwrap_or(0);
        let mut text = if working.len() > 1 {
            fill(pick(seed, "mood.busy.many"), &[("{all}", &join(&names(&working))), ("{n}", &working.len().to_string())])
        } else if elapsed >= 5 {
            fill(pick(seed, "mood.busy.long"), &[("{x}", &x), ("{m}", &elapsed.to_string())])
        } else {
            fill(pick(seed, "mood.busy.one"), &[("{x}", &x), ("{a}", &act)])
        };
        if !fresh.is_empty() {
            let n = fresh.len();
            let extra = if n == 1 {
                fill(pick(seed >> 5, "mood.busy.done_one"), &[("{d}", &task(fresh[0]))])
            } else {
                fill(pick(seed >> 5, "mood.busy.done_many"), &[("{n}", &n.to_string()), ("{all}", &join(&names(&fresh)))])
            };
            text = bare(&text, &title) + &extra;
        }
        let target = fresh.first().map(|s| s.id.clone()).or(Some(lead.id.clone()));
        return Line { text, mood: Mood::Busy, target };
    }

    if !fresh.is_empty() {
        let all_done = list.iter().all(|s| s.status == Status::Done);
        let text = if all_done && list.len() > 1 {
            fill(pick(seed, "mood.done.all"), &[("{all}", &join(&names(&fresh)))])
        } else {
            let s = fresh[0];
            let took = s.last_turn_ms.filter(|ms| *ms >= 60_000).map(|ms| fill(t("mood.done.took"), &[("{m}", &mins(ms).to_string())])).unwrap_or_default();
            fill(pick(seed, "mood.done.one"), &[("{x}", &task(s)), ("{t}", &took)])
        };
        return Line { text, mood: Mood::Happy, target: Some(fresh[0].id.clone()) };
    }

    let exited: Vec<&SessionInfo> = list.iter().filter(|s| s.status == Status::Exited).collect();
    if !exited.is_empty() {
        return Line { text: fill(pick(seed, "mood.exited"), &[("{x}", &task(exited[0]))]), mood: Mood::Sleepy, target: Some(exited[0].id.clone()) };
    }

    let x = task(&list[0]);
    let key = if list.len() > 1 { "mood.free.many" } else { "mood.free.one" };
    let text = fill(pick(seed, key), &[("{n}", &list.len().to_string()), ("{x}", &x)]);
    Line { text, mood: Mood::Chill, target: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sess(slot: usize, name: &str, status: Status, unseen: bool) -> SessionInfo {
        SessionInfo {
            id: format!("id{slot}"),
            slot,
            name: name.into(),
            cwd: "/tmp".into(),
            status,
            unseen,
            title: None,
            last_prompt: None,
            last_message: None,
            activity: Some("Edit: src/main.rs".into()),
            notice: None,
            context_tokens: None,
            context_pct: None,
            tool_count: 0,
            claude_session_id: None,
            transcript_path: None,
            started_at: 0,
            turn_started_at: Some(0),
            last_turn_ms: None,
            screen_prompt: false,
            skill: None,
            todo: None,
            prev_status: None,
        }
    }

    #[test]
    fn compose_by_state() {
        let now = 60_000;
        let l = compose(&[], now, 9, "anh");
        assert_eq!(l.mood, Mood::Chill);

        let l = compose(&[sess(1, "billing-api", Status::Working, false), sess(2, "user-auth", Status::Done, true), sess(3, "web-shop", Status::Done, true)], now, 15, "anh");
        assert_eq!(l.mood, Mood::Busy);
        assert!(l.text.contains("billing api"), "{}", l.text);

        let l = compose(&[sess(1, "billing-api", Status::Done, true), sess(2, "user-auth", Status::Done, true)], now, 15, "anh");
        assert_eq!(l.mood, Mood::Happy);
        assert!(l.text.contains("billing api") && l.text.contains("user auth"), "{}", l.text);

        let l = compose(&[sess(1, "billing-api", Status::Working, false), sess(2, "user-auth", Status::NeedsInput, true)], now, 15, "anh");
        assert_eq!(l.mood, Mood::Waiting);
        assert_eq!(l.target.as_deref(), Some("id2"));
        assert!(l.text.contains("user auth"), "{}", l.text);

        let l = compose(&[sess(1, "billing-api", Status::NeedsInput, true)], now, 15, "sếp");
        assert!(!l.text.contains('{'), "{}", l.text);
    }

    #[test]
    fn address_replaces_whole_words_only() {
        assert_eq!(address("{You} ơi, xong cho {you} rồi, nhanh lắm", "sếp"), "Sếp ơi, xong cho sếp rồi, nhanh lắm");
        assert_eq!(address("Hi {you}", " "), "Hi boss");
    }

    #[test]
    fn samples() {
        let cases: Vec<Vec<SessionInfo>> = vec![
            vec![],
            vec![sess(1, "billing-api", Status::Working, false), sess(2, "user-auth", Status::Done, true), sess(3, "web-shop", Status::Done, true)],
            vec![sess(1, "billing-api", Status::Done, true), sess(2, "user-auth", Status::Done, true)],
            vec![sess(1, "billing-api", Status::Working, false), sess(2, "user-auth", Status::NeedsInput, true)],
            vec![sess(1, "billing-api", Status::Working, false)],
            vec![sess(1, "billing-api", Status::Idle, false)],
        ];
        for c in &cases {
            for k in 0..3 {
                println!("{}", compose(c, 60_000 + k * 31_000, 15, "anh").text);
            }
        }
    }
}

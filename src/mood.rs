use crate::sessions::{SessionInfo, Status};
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
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} và {b}"),
        [rest @ .., last] => format!("{} và {last}", rest.join(", ")),
    }
}

fn doing(s: &SessionInfo) -> &'static str {
    let a = s.activity.as_deref().unwrap_or("");
    let tool = a.split(':').next().unwrap_or("").trim();
    match tool {
        "Bash" => "chạy lệnh",
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => "sửa code",
        "Read" => "đọc code",
        "Grep" | "Glob" => "lục code",
        "WebFetch" | "WebSearch" => "tra cứu",
        "⚡ Skill" => "dùng skill",
        "🤖 Agent" => "nhờ agent phụ",
        "📝 Todo" => "lên kế hoạch",
        t if t.contains("jira") || t.contains("Jira") => "đọc ticket",
        t if t.contains(" · ") => "gọi tool",
        _ => "suy nghĩ",
    }
}

fn bare(t: &str) -> String {
    let mut t = t.trim_end_matches(|c: char| !c.is_alphanumeric()).to_string();
    for tail in [" nè anh", " ạ", " nha", " nè"] {
        if let Some(x) = t.strip_suffix(tail) {
            t = x.to_string();
            break;
        }
    }
    t
}

fn mins(ms: i64) -> i64 {
    ms / 60_000
}

fn pick<'a>(seed: u64, options: &[&'a str]) -> &'a str {
    options[(seed % options.len() as u64) as usize]
}

fn fill(t: impl AsRef<str>, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(t.as_ref().to_string(), |acc, (k, v)| acc.replace(k, v))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub fn address(text: &str, title: &str) -> String {
    let title = title.trim();
    if title.is_empty() || title == "anh" {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        match word.as_str() {
            "anh" => out.push_str(title),
            "Anh" => out.push_str(&capitalize(title)),
            w => out.push_str(w),
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_alphanumeric() {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

pub fn compose(list: &[SessionInfo], now_ms: i64, hour: u32, title: &str) -> Line {
    let pick = |seed: u64, options: &[&str]| address(pick(seed, options), title);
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
        let opts: &[&str] = match hour {
            0..=4 => &["Khuya rồi á anh, nghỉ sớm đi mai code tiếp nha 🌙", "Giờ này còn thức hả anh… em canh cho, anh ngủ đi 😴"],
            5..=10 => &["Chào buổi sáng anh ☀ Hôm nay mình làm ticket nào đây ạ?", "Sáng rồi nè, anh giao việc cho em đi ✨"],
            11..=13 => &["Anh ăn trưa chưa? Ăn xong mình làm tiếp nha 🍱", "Trưa rồi, em rảnh nè, có gì cứ quăng cho em ạ"],
            18..=23 => &["Tối rồi mà vẫn chăm thế anh 😆 Cần em làm gì không?", "Em đang rảnh, anh có muốn em review gì không ạ?"],
            _ => &["Em đang rảnh nè, click em để giao việc nha ✨", "Chưa có session nào, em ngồi đợi anh nè~", "Hôm nay mình fix bug hay làm feature đây anh?"],
        };
        let mood = if hour <= 4 { Mood::Sleepy } else { Mood::Chill };
        return Line { text: pick(seed, opts).to_string(), mood, target: None };
    }

    if !waiting.is_empty() {
        let w = names(&waiting);
        let first = waiting[0];
        let text = if waiting.len() > 1 {
            fill(pick(seed, &["Có {n} session đang chờ anh duyệt: {all} ạ 🙏", "Anh ơi, {all} đều đang đợi anh trả lời nè"]), &[("{n}", &waiting.len().to_string()), ("{all}", &join(&w))])
        } else {
            let mut t = fill(
                pick(seed, &["Em đang cần anh duyệt cho {x} ạ 🙏", "Anh ơi, {x} đang chờ anh bấm quyền nè", "{x} hỏi anh một câu, anh xem giúp em với ạ", "Em kẹt ở {x} rồi, anh duyệt giúp em nha"]),
                &[("{x}", &w[0])],
            );
            if !working.is_empty() {
                let opts: &[&str] = if working.len() > 1 { &[", {y} em vẫn đang làm tiếp ạ", ", mấy cái kia em vẫn chạy bình thường"] } else { &[", {y} em vẫn đang làm tiếp ạ", ", trong lúc đó em vẫn lo {y} nha"] };
                t = bare(&t) + &fill(pick(seed >> 3, opts), &[("{y}", &join(&names(&working)))]);
            }
            t
        };
        return Line { text, mood: Mood::Waiting, target: Some(first.id.clone()) };
    }

    if !working.is_empty() {
        let lead = working.iter().max_by_key(|s| s.turn_started_at.map(|t| now_ms - t).unwrap_or(0)).copied().unwrap_or(working[0]);
        let x = task(lead);
        let act = doing(lead);
        let elapsed = lead.turn_started_at.map(|t| mins(now_ms - t)).unwrap_or(0);
        let mut text = if working.len() > 1 {
            fill(pick(seed, &["Em đang chạy song song {all} cho anh nè 💪", "{n} việc cùng lúc luôn: {all}, anh đợi em xíu nha", "Em bận tay quá, đang lo {all} ạ"]), &[("{all}", &join(&names(&working))), ("{n}", &working.len().to_string())])
        } else if elapsed >= 5 {
            fill(pick(seed, &["{x} chạy {m} phút rồi, sắp xong rồi anh ơi 💪", "Em vẫn đang cày {x} nè ({m} phút), anh pha ly cà phê đợi em nha ☕"]), &[("{x}", &x), ("{m}", &elapsed.to_string())])
        } else {
            fill(pick(seed, &["Em đang {a} cho {x} nè anh", "Đang xử lý {x} cho anh, em {a} xíu ạ", "{x}: em đang {a}, đợi em chút nha ✍"]), &[("{x}", &x), ("{a}", act)])
        };
        if !fresh.is_empty() {
            let n = fresh.len();
            let extra = if n == 1 {
                fill(pick(seed >> 5, &[", còn {d} xong rồi ạ ✅", ", {d} thì done rồi nha"]), &[("{d}", &task(fresh[0]))])
            } else {
                fill(pick(seed >> 5, &[", {n} cái kia done rồi ạ ✅", ", xong {all} rồi nha"]), &[("{n}", &n.to_string()), ("{all}", &join(&names(&fresh)))])
            };
            text = bare(&text) + &extra;
        }
        let target = fresh.first().map(|s| s.id.clone()).or(Some(lead.id.clone()));
        return Line { text, mood: Mood::Busy, target };
    }

    if !fresh.is_empty() {
        let all_done = list.iter().all(|s| s.status == Status::Done);
        let text = if all_done && list.len() > 1 {
            fill(pick(seed, &["Tất cả done rồi ạ! Xong {all} rồi nha anh 🎉", "Xong hết rồi anh ơi 🎉 {all} đều ổn rồi ạ", "Done sạch sẽ: {all}. Anh check giúp em nha ✨"]), &[("{all}", &join(&names(&fresh)))])
        } else {
            let s = fresh[0];
            let took = s.last_turn_ms.filter(|ms| *ms >= 60_000).map(|ms| format!(" ({} phút)", mins(ms))).unwrap_or_default();
            fill(pick(seed, &["Xong {x} rồi nha anh{t} ✅", "{x} done rồi ạ{t}, anh xem kết quả giúp em 🎉", "Em làm xong {x} rồi nè{t}, khen em đi 😆"]), &[("{x}", &task(s)), ("{t}", &took)])
        };
        return Line { text, mood: Mood::Happy, target: Some(fresh[0].id.clone()) };
    }

    let exited: Vec<&SessionInfo> = list.iter().filter(|s| s.status == Status::Exited).collect();
    if !exited.is_empty() {
        return Line {
            text: fill(pick(seed, &["{x} thoát mất rồi anh ơi, đóng nó đi rồi mở lại nha", "Claude ở {x} tắt rồi ạ, chuột phải để đóng session nha"]), &[("{x}", &task(exited[0]))]),
            mood: Mood::Sleepy,
            target: Some(exited[0].id.clone()),
        };
    }

    let x = task(&list[0]);
    let opts: &[&str] = if list.len() > 1 {
        &["{n} session đang rảnh, anh giao thêm việc cho em nha ✨", "Em xong việc rồi, ngồi chờ anh ở {x} nè~", "Rảnh tay rồi ạ, anh muốn em làm gì tiếp?"]
    } else {
        &["Em xong việc rồi, ngồi chờ anh ở {x} nè~", "Rảnh tay rồi ạ, anh muốn em làm gì tiếp?", "Có gì mới cho {x} không anh? Em sẵn sàng rồi 💙"]
    };
    let text = fill(
        pick(seed, opts),
        &[("{n}", &list.len().to_string()), ("{x}", &x)],
    );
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
        assert!(!l.text.split(|c: char| !c.is_alphanumeric()).any(|w| w == "anh" || w == "Anh"), "{}", l.text);
    }

    #[test]
    fn address_replaces_whole_words_only() {
        assert_eq!(address("Anh ơi, xong cho anh rồi, nhanh lắm", "sếp"), "Sếp ơi, xong cho sếp rồi, nhanh lắm");
        assert_eq!(address("Anh ơi", "anh"), "Anh ơi");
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

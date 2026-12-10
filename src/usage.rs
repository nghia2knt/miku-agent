use chrono::{DateTime, Duration, Local, TimeZone, Timelike, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::SystemTime;
use walkdir::WalkDir;

const BLOCK_HOURS: i64 = 5;

#[derive(Clone, Copy, Default, Serialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_write: u64,
    pub cache_read: u64,
}

impl Tokens {
    fn add(&mut self, o: &Tokens) {
        self.input += o.input;
        self.output += o.output;
        self.cache_write += o.cache_write;
        self.cache_read += o.cache_read;
    }
}

#[derive(Clone, Serialize)]
pub struct ModelUsage {
    pub model: String,
    pub tokens: Tokens,
    pub messages: u64,
}

#[derive(Clone, Serialize, Default)]
pub struct UsageReport {
    pub today: Tokens,
    pub today_messages: u64,
    pub today_sessions: usize,
    pub by_model: Vec<ModelUsage>,
    pub block: Tokens,
    pub block_messages: u64,
    pub block_start: Option<i64>,
    pub block_end: Option<i64>,
    pub burn_per_min: u64,
    pub updated_at: i64,
}

#[derive(Clone)]
struct Entry {
    key: String,
    ts: DateTime<Utc>,
    model: String,
    session: String,
    tokens: Tokens,
}

#[derive(Default)]
struct FileCache {
    offset: u64,
    entries: Vec<Entry>,
}

#[derive(Default)]
pub struct UsageScanner {
    files: HashMap<PathBuf, FileCache>,
}

impl UsageScanner {
    pub fn scan(&mut self) -> UsageReport {
        let now = Utc::now();
        let midnight = Local::now()
            .with_hour(0)
            .and_then(|d| d.with_minute(0))
            .and_then(|d| d.with_second(0))
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or(now - Duration::hours(24));
        let horizon = midnight.min(now - Duration::hours(BLOCK_HOURS * 2));
        let horizon_sys: SystemTime = horizon.into();

        let Some(root) = dirs::home_dir().map(|h| h.join(".claude").join("projects")) else {
            return UsageReport::default();
        };

        let mut live = HashSet::new();
        for e in WalkDir::new(&root).max_depth(4).into_iter().flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if meta.modified().map(|m| m < horizon_sys).unwrap_or(true) {
                continue;
            }
            live.insert(p.to_path_buf());
            let cache = self.files.entry(p.to_path_buf()).or_default();
            if meta.len() < cache.offset {
                *cache = FileCache::default();
            }
            if meta.len() > cache.offset {
                read_new(p, cache);
            }
        }
        self.files.retain(|p, _| live.contains(p));

        let mut seen = HashSet::new();
        let mut recent: Vec<&Entry> = Vec::new();
        for c in self.files.values() {
            for e in &c.entries {
                if e.ts >= horizon && seen.insert(e.key.as_str()) {
                    recent.push(e);
                }
            }
        }
        recent.sort_by_key(|e| e.ts);

        let mut r = UsageReport { updated_at: now.timestamp_millis(), ..Default::default() };
        let mut models: BTreeMap<String, ModelUsage> = BTreeMap::new();
        let mut sessions = HashSet::new();
        for e in recent.iter().filter(|e| e.ts >= midnight) {
            r.today.add(&e.tokens);
            r.today_messages += 1;
            sessions.insert(e.session.as_str());
            let m = models.entry(e.model.clone()).or_insert_with(|| ModelUsage {
                model: e.model.clone(),
                tokens: Tokens::default(),
                messages: 0,
            });
            m.tokens.add(&e.tokens);
            m.messages += 1;
        }
        r.today_sessions = sessions.len();
        let mut by_model: Vec<ModelUsage> = models.into_values().collect();
        by_model.sort_by_key(|m| std::cmp::Reverse(m.tokens.output + m.tokens.input + m.tokens.cache_write));
        r.by_model = by_model;

        let mut block_start: Option<DateTime<Utc>> = None;
        let mut last_ts: Option<DateTime<Utc>> = None;
        let mut block_entries: Vec<&Entry> = Vec::new();
        for e in &recent {
            let expired = block_start.map(|s| e.ts >= s + Duration::hours(BLOCK_HOURS)).unwrap_or(true);
            let gap = last_ts.map(|l| e.ts - l >= Duration::hours(BLOCK_HOURS)).unwrap_or(false);
            if expired || gap {
                block_start = Some(floor_hour(e.ts));
                block_entries.clear();
            }
            block_entries.push(e);
            last_ts = Some(e.ts);
        }
        if let Some(start) = block_start {
            let end = start + Duration::hours(BLOCK_HOURS);
            if now < end {
                for e in &block_entries {
                    r.block.add(&e.tokens);
                    r.block_messages += 1;
                }
                r.block_start = Some(start.timestamp_millis());
                r.block_end = Some(end.timestamp_millis());
                let mins = ((now - start).num_minutes()).max(1) as u64;
                r.burn_per_min = (r.block.input + r.block.output + r.block.cache_write) / mins;
            }
        }
        r
    }
}

fn floor_hour(t: DateTime<Utc>) -> DateTime<Utc> {
    Utc.timestamp_opt(t.timestamp() - t.timestamp() % 3600, 0).single().unwrap_or(t)
}

fn read_new(path: &std::path::Path, cache: &mut FileCache) {
    let Ok(mut f) = File::open(path) else { return };
    if f.seek(SeekFrom::Start(cache.offset)).is_err() {
        return;
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return;
    }
    let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else { return };
    let chunk = &buf[..=last_nl];
    cache.offset += chunk.len() as u64;
    for line in chunk.split(|&b| b == b'\n') {
        if line.is_empty() || !contains(line, b"\"usage\"") || !contains(line, b"\"assistant\"") {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else { continue };
        if let Some(e) = parse_entry(&v) {
            cache.entries.push(e);
        }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn parse_entry(v: &Value) -> Option<Entry> {
    if v.get("type")?.as_str()? != "assistant" {
        return None;
    }
    let msg = v.get("message")?;
    let u = msg.get("usage")?;
    let ts = DateTime::parse_from_rfc3339(v.get("timestamp")?.as_str()?).ok()?.with_timezone(&Utc);
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    let id = msg.get("id").and_then(Value::as_str).unwrap_or("");
    let req = v.get("requestId").and_then(Value::as_str).unwrap_or("");
    let key = if id.is_empty() && req.is_empty() {
        v.get("uuid").and_then(Value::as_str).unwrap_or("").to_string()
    } else {
        format!("{id}:{req}")
    };
    let model = msg.get("model").and_then(Value::as_str).unwrap_or("unknown").to_string();
    if model == "<synthetic>" {
        return None;
    }
    Some(Entry {
        key,
        ts,
        model,
        session: v.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string(),
        tokens: Tokens {
            input: n("input_tokens"),
            output: n("output_tokens"),
            cache_write: n("cache_creation_input_tokens"),
            cache_read: n("cache_read_input_tokens"),
        },
    })
}

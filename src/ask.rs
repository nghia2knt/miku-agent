use crate::sessions::AppState;
use serde_json::{json, Map, Value};
use std::sync::atomic::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub multi: bool,
    pub options: Vec<Choice>,
}

pub struct Ask {
    pub id: u64,
    pub sid: String,
    pub questions: Vec<Question>,
    input: Value,
    req: Option<tiny_http::Request>,
}

#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub picked: Vec<Vec<bool>>,
    pub other_on: Vec<bool>,
    pub other: Vec<String>,
    pub cursor: (usize, usize),
}

impl Draft {
    pub fn new(questions: &[Question]) -> Self {
        Self {
            picked: questions.iter().map(|q| vec![false; q.options.len()]).collect(),
            other_on: vec![false; questions.len()],
            other: vec![String::new(); questions.len()],
            cursor: (0, 0),
        }
    }

    pub fn toggle(&mut self, q: &Question, qi: usize, oi: usize) {
        if q.multi {
            self.picked[qi][oi] = !self.picked[qi][oi];
        } else {
            self.picked[qi].iter_mut().enumerate().for_each(|(i, p)| *p = i == oi);
            self.other_on[qi] = false;
        }
    }

    pub fn set_other(&mut self, q: &Question, qi: usize, on: bool) {
        self.other_on[qi] = on;
        if on && !q.multi {
            self.picked[qi].iter_mut().for_each(|p| *p = false);
        }
    }

    pub fn answer(&self, q: &Question, qi: usize) -> Option<String> {
        let mut parts: Vec<String> = q.options.iter().zip(&self.picked[qi]).filter(|(_, p)| **p).map(|(o, _)| o.label.clone()).collect();
        let other = self.other[qi].trim();
        if self.other_on[qi] && !other.is_empty() {
            parts.push(other.to_string());
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    pub fn answers(&self, questions: &[Question]) -> Option<Map<String, Value>> {
        let mut out = Map::new();
        for (qi, q) in questions.iter().enumerate() {
            out.insert(q.question.clone(), Value::String(self.answer(q, qi)?));
        }
        Some(out)
    }

    pub fn move_cursor(&mut self, qs: &[Question], down: bool) {
        let (qi, row) = self.cursor;
        let rows = qs[qi].options.len() + 1;
        self.cursor = match (down, row) {
            (true, r) if r + 1 < rows => (qi, r + 1),
            (true, _) if qi + 1 < qs.len() => (qi + 1, 0),
            (false, r) if r > 0 => (qi, r - 1),
            (false, _) if qi > 0 => (qi - 1, qs[qi - 1].options.len()),
            _ => self.cursor,
        };
    }

    pub fn jump_question(&mut self, qs: &[Question], forward: bool) {
        let qi = self.cursor.0;
        let next = if forward { (qi + 1) % qs.len() } else { (qi + qs.len() - 1) % qs.len() };
        self.cursor = (next, 0);
    }

    pub fn activate(&mut self, qs: &[Question], row: usize) -> bool {
        let qi = self.cursor.0;
        let q = &qs[qi];
        self.cursor.1 = row;
        if row < q.options.len() {
            self.toggle(q, qi, row);
            false
        } else {
            let on = !(self.other_on[qi] && q.multi);
            self.set_other(q, qi, on);
            on
        }
    }

    pub fn is_on(&self, qs: &[Question], qi: usize, row: usize) -> bool {
        if row < qs[qi].options.len() {
            self.picked[qi][row]
        } else {
            self.other_on[qi]
        }
    }

    pub fn next_unanswered(&self, qs: &[Question]) -> Option<usize> {
        let qi = self.cursor.0;
        (0..qs.len()).map(|i| (qi + 1 + i) % qs.len()).find(|&i| self.answer(&qs[i], i).is_none())
    }
}

pub fn parse(input: &Value) -> Option<Vec<Question>> {
    let qs = input.get("questions")?.as_array()?;
    let out: Vec<Question> = qs
        .iter()
        .filter_map(|q| {
            let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            let options: Vec<Choice> = q
                .get("options")?
                .as_array()?
                .iter()
                .map(|o| Choice { label: text(o, "label"), description: text(o, "description") })
                .filter(|o| !o.label.is_empty())
                .collect();
            let question = text(q, "question");
            (!question.is_empty() && !options.is_empty()).then(|| Question {
                question,
                header: text(q, "header"),
                multi: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
                options,
            })
        })
        .collect();
    (!out.is_empty() && out.len() == qs.len()).then_some(out)
}

pub fn reply(input: &Value, answers: Map<String, Value>) -> Value {
    let mut updated = input.clone();
    updated["answers"] = Value::Object(answers);
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "updatedInput": updated
        }
    })
}

pub fn push(state: &AppState, sid: &str, input: Value, req: tiny_http::Request) {
    let Some(questions) = parse(&input) else {
        let _ = req.respond(tiny_http::Response::empty(204));
        return;
    };
    let id = state.ask_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let mut asks = state.asks.lock().unwrap();
    for old in asks.iter_mut().filter(|a| a.sid == sid) {
        if let Some(r) = old.req.take() {
            let _ = r.respond(tiny_http::Response::empty(204));
        }
    }
    asks.retain(|a| a.sid != sid);
    asks.push(Ask { id, sid: sid.to_string(), questions, input, req: Some(req) });
    drop(asks);
    state.notify();
}

pub fn pending(state: &AppState, sid: &str) -> Option<(u64, Vec<Question>)> {
    state.asks.lock().unwrap().iter().find(|a| a.sid == sid).map(|a| (a.id, a.questions.clone()))
}

pub fn latest(state: &AppState) -> Option<(u64, String)> {
    state.asks.lock().unwrap().iter().max_by_key(|a| a.id).map(|a| (a.id, a.sid.clone()))
}

fn take(state: &AppState, id: u64) -> Option<Ask> {
    let mut asks = state.asks.lock().unwrap();
    let i = asks.iter().position(|a| a.id == id)?;
    Some(asks.remove(i))
}

pub fn answer(state: &AppState, id: u64, answers: Map<String, Value>) {
    if let Some(mut a) = take(state, id) {
        if let Some(r) = a.req.take() {
            let body = reply(&a.input, answers).to_string();
            let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
            let _ = r.respond(tiny_http::Response::from_string(body).with_header(header));
        }
    }
    state.notify();
}

pub fn skip(state: &AppState, id: u64) {
    if let Some(mut a) = take(state, id) {
        if let Some(r) = a.req.take() {
            let _ = r.respond(tiny_http::Response::empty(204));
        }
    }
    state.notify();
}

pub fn drop_for(state: &AppState, sid: &str) {
    let ids: Vec<u64> = state.asks.lock().unwrap().iter().filter(|a| a.sid == sid).map(|a| a.id).collect();
    for id in ids {
        skip(state, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Value {
        json!({"questions": [
            {"question": "Color?", "header": "Color", "multiSelect": false,
             "options": [{"label": "Red", "description": "warm"}, {"label": "Blue", "description": "cool"}]},
            {"question": "Extras?", "header": "Extras", "multiSelect": true,
             "options": [{"label": "Sound", "description": ""}, {"label": "Notify", "description": ""}]}
        ]})
    }

    #[test]
    fn builds_answers() {
        let input = input();
        let qs = parse(&input).unwrap();
        assert_eq!(qs.len(), 2);
        assert!(qs[1].multi);
        let mut d = Draft::new(&qs);
        assert!(d.answers(&qs).is_none());
        d.toggle(&qs[0], 0, 0);
        d.toggle(&qs[0], 0, 1);
        d.toggle(&qs[1], 1, 0);
        d.toggle(&qs[1], 1, 1);
        d.set_other(&qs[1], 1, true);
        d.other[1] = " màu khác ".into();
        let a = d.answers(&qs).unwrap();
        assert_eq!(a["Color?"], "Blue");
        assert_eq!(a["Extras?"], "Sound, Notify, màu khác");
        d.set_other(&qs[0], 0, true);
        assert!(d.answers(&qs).is_none());
        d.other[0] = "Green".into();
        assert_eq!(d.answers(&qs).unwrap()["Color?"], "Green");
        let r = reply(&input, d.answers(&qs).unwrap());
        assert_eq!(r["hookSpecificOutput"]["permissionDecision"], "allow");
        assert_eq!(r["hookSpecificOutput"]["updatedInput"]["questions"], input["questions"]);
        assert_eq!(r["hookSpecificOutput"]["updatedInput"]["answers"]["Color?"], "Green");
    }

    #[test]
    fn keyboard_navigation() {
        let qs = parse(&input()).unwrap();
        let mut d = Draft::new(&qs);
        d.move_cursor(&qs, false);
        assert_eq!(d.cursor, (0, 0));
        d.move_cursor(&qs, true);
        d.move_cursor(&qs, true);
        assert_eq!(d.cursor, (0, 2));
        d.move_cursor(&qs, true);
        assert_eq!(d.cursor, (1, 0));
        d.move_cursor(&qs, false);
        assert_eq!(d.cursor, (0, 2));
        assert!(d.activate(&qs, 2));
        assert!(d.other_on[0]);
        assert!(!d.activate(&qs, 1));
        assert!(!d.other_on[0] && d.picked[0][1]);
        assert_eq!(d.next_unanswered(&qs), Some(1));
        d.jump_question(&qs, true);
        assert_eq!(d.cursor, (1, 0));
        d.activate(&qs, 0);
        d.activate(&qs, 1);
        assert!(d.is_on(&qs, 1, 0) && d.is_on(&qs, 1, 1));
        assert_eq!(d.next_unanswered(&qs), None);
        d.jump_question(&qs, true);
        assert_eq!(d.cursor, (0, 0));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse(&json!({})).is_none());
        assert!(parse(&json!({"questions": [{"question": "x", "options": []}]})).is_none());
    }
}

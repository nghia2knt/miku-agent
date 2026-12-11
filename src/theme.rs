use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, RwLock};

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Theme {
    pub accent: String,
    pub background: String,
    pub text: String,
    pub muted: String,
    pub working: String,
    pub waiting: String,
    pub done: String,
    pub alert: String,
    pub special: String,
    pub opacity: u8,
}

fn mk(c: [&str; 9]) -> Theme {
    Theme {
        accent: c[0].into(),
        background: c[1].into(),
        text: c[2].into(),
        muted: c[3].into(),
        working: c[4].into(),
        waiting: c[5].into(),
        done: c[6].into(),
        alert: c[7].into(),
        special: c[8].into(),
        opacity: 95,
    }
}

impl Default for Theme {
    fn default() -> Self {
        presets()[0].1.clone()
    }
}

pub fn presets() -> Vec<(&'static str, Theme)> {
    vec![
        ("Miku", mk(["#39c5bb", "#0b1017", "#dfe8f0", "#8796a6", "#4f8cff", "#ffb020", "#4cd28a", "#ff3b5c", "#b07cff"])),
        ("Sakura", mk(["#ff8fb8", "#1a0f16", "#f5e6ee", "#a88d9b", "#8fa8ff", "#ffc15e", "#7ad9a0", "#ff4d6d", "#d69bff"])),
        ("Ocean", mk(["#4fb3ff", "#08121e", "#dbe9f7", "#7f97ad", "#5ad1e6", "#ffbf47", "#5fd68f", "#ff5a5a", "#9d8cff"])),
        ("Lavender", mk(["#b48cff", "#120f1c", "#e8e2f5", "#978fae", "#6fa0ff", "#ffc857", "#6fd6a0", "#ff5c7a", "#ff9ad5"])),
        ("Sunset", mk(["#ff8a3d", "#1a110b", "#f5e9df", "#a8968a", "#5aa9ff", "#ffd23f", "#6bd18c", "#ff4757", "#c38bff"])),
        ("Mono", mk(["#e0e0e0", "#111111", "#eeeeee", "#8a8a8a", "#a0a0a0", "#d0b060", "#9fcf9f", "#e06060", "#b0a0d0"])),
    ]
}

pub fn parse(s: &str) -> Option<Color32> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(Color32::from_rgb(v(0)?, v(2)?, v(4)?))
}

pub fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

impl Theme {
    pub fn fields_mut(&mut self) -> [(&'static str, &mut String); 9] {
        [
            ("app.c.accent", &mut self.accent),
            ("app.c.background", &mut self.background),
            ("app.c.text", &mut self.text),
            ("app.c.muted", &mut self.muted),
            ("app.c.working", &mut self.working),
            ("app.c.waiting", &mut self.waiting),
            ("app.c.done", &mut self.done),
            ("app.c.alert", &mut self.alert),
            ("app.c.special", &mut self.special),
        ]
    }

    pub fn normalized(mut self) -> Self {
        let def = Theme::default();
        let defaults = [def.accent, def.background, def.text, def.muted, def.working, def.waiting, def.done, def.alert, def.special];
        for ((_, v), d) in self.fields_mut().into_iter().zip(defaults) {
            *v = parse(v).map(to_hex).unwrap_or(d);
        }
        self.opacity = self.opacity.clamp(40, 100);
        self
    }
}

#[derive(Clone, Copy)]
struct Palette {
    accent: Color32,
    text: Color32,
    muted: Color32,
    dim: Color32,
    working: Color32,
    waiting: Color32,
    done: Color32,
    alert: Color32,
    special: Color32,
    link: Color32,
    glass: Color32,
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

fn palette(t: &Theme) -> Palette {
    let t = t.clone().normalized();
    let c = |s: &str| parse(s).unwrap_or(Color32::GRAY);
    let (bg, muted, working) = (c(&t.background), c(&t.muted), c(&t.working));
    let alpha = (t.opacity as f32 / 100.0 * 255.0).round() as u8;
    Palette {
        accent: c(&t.accent),
        text: c(&t.text),
        muted,
        dim: mix(muted, bg, 0.35),
        working,
        waiting: c(&t.waiting),
        done: c(&t.done),
        alert: c(&t.alert),
        special: c(&t.special),
        link: mix(working, Color32::WHITE, 0.35),
        glass: Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), alpha),
    }
}

struct State {
    live: Theme,
    preview: Option<Theme>,
    pal: Palette,
}

static STATE: LazyLock<RwLock<State>> = LazyLock::new(|| {
    let live = Theme::default();
    RwLock::new(State { pal: palette(&live), live, preview: None })
});
static GENERATION: AtomicU64 = AtomicU64::new(1);

fn update(f: impl FnOnce(&mut State)) {
    let mut s = STATE.write().unwrap();
    let before = s.preview.clone().unwrap_or_else(|| s.live.clone());
    f(&mut s);
    let after = s.preview.clone().unwrap_or_else(|| s.live.clone());
    if before != after {
        s.pal = palette(&after);
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn set(theme: &Theme) {
    let theme = theme.clone();
    update(|s| s.live = theme);
}

pub fn set_preview(theme: Option<&Theme>) {
    let theme = theme.cloned();
    update(|s| s.preview = theme);
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

fn pal() -> Palette {
    STATE.read().unwrap().pal
}

pub fn accent() -> Color32 {
    pal().accent
}
pub fn text() -> Color32 {
    pal().text
}
pub fn muted() -> Color32 {
    pal().muted
}
pub fn dim() -> Color32 {
    pal().dim
}
pub fn working() -> Color32 {
    pal().working
}
pub fn waiting() -> Color32 {
    pal().waiting
}
pub fn done() -> Color32 {
    pal().done
}
pub fn alert() -> Color32 {
    pal().alert
}
pub fn special() -> Color32 {
    pal().special
}
pub fn link() -> Color32 {
    pal().link
}
pub fn glass() -> Color32 {
    pal().glass
}

pub fn on_accent() -> Color32 {
    let a = accent();
    let lum = 0.299 * a.r() as f32 + 0.587 * a.g() as f32 + 0.114 * a.b() as f32;
    if lum > 140.0 {
        Color32::from_rgb(10, 14, 18)
    } else {
        Color32::WHITE
    }
}

pub fn visuals() -> eframe::egui::Visuals {
    let p = pal();
    let mut v = eframe::egui::Visuals::dark();
    v.selection.bg_fill = p.accent.gamma_multiply(0.55);
    v.selection.stroke.color = p.text;
    v.hyperlink_color = p.link;
    let bg = p.glass.to_opaque();
    v.panel_fill = bg;
    v.window_fill = mix(bg, Color32::WHITE, 0.04);
    v.extreme_bg_color = mix(bg, Color32::BLACK, 0.4);
    v.faint_bg_color = mix(bg, Color32::WHITE, 0.03);
    v.override_text_color = Some(p.text);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_bad_colors() {
        let t = Theme { accent: "red".into(), opacity: 5, ..Theme::default() }.normalized();
        assert_eq!(t.accent, "#39c5bb");
        assert_eq!(t.opacity, 40);
        assert_eq!(parse("#FFA000"), Some(Color32::from_rgb(255, 160, 0)));
        assert_eq!(to_hex(Color32::from_rgb(1, 2, 255)), "#0102ff");
    }

    #[test]
    fn presets_are_valid() {
        for (name, t) in presets() {
            assert_eq!(t.clone().normalized(), t, "{name}");
        }
    }
}

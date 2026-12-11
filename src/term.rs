use crate::sessions::{self, AppState};
use eframe::egui::{self, text::LayoutJob, Color32, FontId, Key, Rect, Sense, TextFormat, Vec2};

const FONT_SIZE: f32 = 12.5;
const BG: Color32 = Color32::from_rgb(11, 17, 23);
const FG: Color32 = Color32::from_rgb(219, 229, 238);

fn ansi(i: u8) -> Color32 {
    const BASE: [(u8, u8, u8); 16] = [
        (26, 37, 49), (255, 92, 112), (76, 210, 138), (255, 196, 84), (79, 140, 255), (176, 124, 255), (57, 197, 187), (219, 229, 238),
        (92, 107, 122), (255, 128, 149), (110, 231, 165), (255, 214, 120), (122, 168, 255), (200, 160, 255), (111, 227, 218), (255, 255, 255),
    ];
    match i {
        0..=15 => {
            let (r, g, b) = BASE[i as usize];
            Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let i = i - 16;
            let c = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(c(i / 36), c((i / 6) % 6), c(i % 6))
        }
        _ => {
            let v = 8 + (i - 232) * 10;
            Color32::from_rgb(v, v, v)
        }
    }
}

fn color(c: vt100::Color, default: Color32) -> Color32 {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Idx(i) => ansi(i),
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

pub fn replies(data: &[u8], scr: &vt100::Screen) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < data.len() {
        if data[i] != 0x1b || data[i + 1] != b'[' {
            i += 1;
            continue;
        }
        let start = i + 2;
        let mut j = start;
        while j < data.len() && (0x30..=0x3f).contains(&data[j]) {
            j += 1;
        }
        if j >= data.len() {
            break;
        }
        match (&data[start..j], data[j]) {
            (b"" | b"0", b'c') => out.extend_from_slice(b"\x1b[?62;22c"),
            (b">" | b">0", b'c') => out.extend_from_slice(b"\x1b[>0;10;1c"),
            (b"5", b'n') => out.extend_from_slice(b"\x1b[0n"),
            (b"6", b'n') => {
                let (r, c) = scr.cursor_position();
                out.extend_from_slice(format!("\x1b[{};{}R", r + 1, c + 1).as_bytes());
            }
            (b">" | b">0", b'q') => out.extend_from_slice(b"\x1bP>|Ani Agent\x1b\\"),
            _ => {}
        }
        i = j + 1;
    }
    out
}

fn key_bytes(key: Key, m: egui::Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let arrow = |c: char| Some(if app_cursor { format!("\x1bO{c}") } else { format!("\x1b[{c}") }.into_bytes());
    if m.ctrl && !m.command {
        let name = key.name();
        if name.len() == 1 {
            let ch = name.chars().next()?.to_ascii_uppercase();
            if ch.is_ascii_uppercase() {
                return Some(vec![ch as u8 - b'A' + 1]);
            }
        }
    }
    match key {
        Key::Enter if m.shift || m.alt => Some(b"\x1b\r".to_vec()),
        Key::Enter => Some(b"\r".to_vec()),
        Key::Backspace if m.alt => Some(b"\x1b\x7f".to_vec()),
        Key::Backspace => Some(vec![0x7f]),
        Key::Tab if m.shift => Some(b"\x1b[Z".to_vec()),
        Key::Tab => Some(b"\t".to_vec()),
        Key::Escape => Some(b"\x1b".to_vec()),
        Key::ArrowUp => arrow('A'),
        Key::ArrowDown => arrow('B'),
        Key::ArrowRight if m.alt => Some(b"\x1bf".to_vec()),
        Key::ArrowLeft if m.alt => Some(b"\x1bb".to_vec()),
        Key::ArrowRight => arrow('C'),
        Key::ArrowLeft => arrow('D'),
        Key::Home => Some(b"\x1b[H".to_vec()),
        Key::End => Some(b"\x1b[F".to_vec()),
        Key::PageUp => Some(b"\x1b[5~".to_vec()),
        Key::PageDown => Some(b"\x1b[6~".to_vec()),
        Key::Delete => Some(b"\x1b[3~".to_vec()),
        _ => None,
    }
}

type Cell = (i32, u16);

pub struct TermView {
    pub scroll: usize,
    sel: Option<(Cell, Cell)>,
    sel_id: String,
}

fn ordered(a: Cell, b: Cell) -> (Cell, Cell) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

fn selected_text(scr: &vt100::Screen, a: Cell, b: Cell) -> String {
    let (rows, cols) = scr.size();
    let ((r0, c0), (r1, c1)) = ordered(a, b);
    if r1 < 0 || r0 >= rows as i32 {
        return String::new();
    }
    let (r0, c0) = if r0 < 0 { (0, 0) } else { (r0 as u16, c0) };
    let (r1, c1) = if r1 >= rows as i32 { (rows - 1, cols) } else { (r1 as u16, (c1 + 1).min(cols)) };
    let text = scr.contents_between(r0, c0, r1, c1);
    text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n")
}

fn word_bounds(scr: &vt100::Screen, row: u16, col: u16) -> (u16, u16) {
    let (_, cols) = scr.size();
    let is_word = |c: u16| {
        scr.cell(row, c)
            .map(|x| x.contents())
            .map(|s| !s.is_empty() && s.chars().all(|ch| ch.is_alphanumeric() || "-_./~:@#%+=".contains(ch)))
            .unwrap_or(false)
    };
    if !is_word(col) {
        return (col, col);
    }
    let (mut a, mut b) = (col, col);
    while a > 0 && is_word(a - 1) {
        a -= 1;
    }
    while b + 1 < cols && is_word(b + 1) {
        b += 1;
    }
    (a, b)
}

impl TermView {
    pub fn new() -> Self {
        Self { scroll: 0, sel: None, sel_id: String::new() }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, state: &AppState, id: &str) {
        let Some(screen) = state.screen(id) else { return };
        let font = FontId::monospace(FONT_SIZE);
        let cw = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
        let rh = ui.fonts_mut(|f| f.row_height(&font));
        let rect = ui.available_rect_before_wrap();
        let cols = ((rect.width() - 8.0) / cw).floor().max(20.0) as u16;
        let rows = ((rect.height() - 8.0) / rh).floor().max(4.0) as u16;
        let size = screen.lock().unwrap().screen().size();
        if size != (rows, cols) {
            sessions::resize(state, id, cols, rows);
        }

        if self.sel_id != id {
            self.sel = None;
            self.sel_id = id.to_string();
        }
        let tid = egui::Id::unique(("term", id));
        let resp = ui.interact(rect, tid, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Text);
        let origin = rect.min + Vec2::new(6.0, 4.0);
        let cell_at = |p: egui::Pos2| -> Cell {
            let r = ((p.y - origin.y) / rh).floor() as i32;
            let c = ((p.x - origin.x) / cw).floor().clamp(0.0, cols.saturating_sub(1) as f32) as u16;
            (r.clamp(0, rows.saturating_sub(1) as i32), c)
        };
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        if resp.clicked() {
            self.sel = None;
        }
        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                let c = cell_at(p);
                self.sel = Some((c, c));
            }
        }
        if resp.dragged() {
            if let (Some(p), Some((a, _))) = (resp.interact_pointer_pos(), self.sel) {
                self.sel = Some((a, cell_at(p)));
            }
        }
        let focused = resp.has_focus();
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    tid,
                    egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
                )
            });
        }

        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy.abs() > 0.5 {
                let lines = (dy / rh).round() as i64;
                let before = self.scroll;
                self.scroll = (self.scroll as i64 + lines).clamp(0, 3000) as usize;
                let delta = self.scroll as i32 - before as i32;
                if let Some((a, b)) = self.sel.as_mut() {
                    a.0 += delta;
                    b.0 += delta;
                }
            }
        }

        let mut parser = screen.lock().unwrap();
        parser.screen_mut().set_scrollback(self.scroll);
        self.scroll = parser.screen().scrollback();
        let scr = parser.screen();

        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let (r, c) = cell_at(p);
                let (a, b) = word_bounds(scr, r as u16, c);
                self.sel = Some(((r, a), (r, b)));
            }
        }
        let mut copy = false;
        let mut select_all = false;
        resp.context_menu(|ui| {
            if ui.add_enabled(self.sel.is_some(), egui::Button::new(tr!("term.copy")).shortcut_text("⌘C")).clicked() {
                copy = true;
                ui.close();
            }
            if ui.add(egui::Button::new(tr!("term.select_all")).shortcut_text("⌘A")).clicked() {
                select_all = true;
                ui.close();
            }
        });
        if focused {
            ui.input(|i| {
                for e in &i.events {
                    match e {
                        egui::Event::Copy | egui::Event::Cut => copy = true,
                        egui::Event::Key { key: Key::A, pressed: true, modifiers, .. } if modifiers.command => select_all = true,
                        _ => {}
                    }
                }
            });
        }
        if select_all {
            let (r, c) = scr.size();
            self.sel = Some(((0, 0), (r as i32 - 1, c.saturating_sub(1))));
        }
        if copy {
            if let Some((a, b)) = self.sel {
                let text = selected_text(scr, a, b);
                if !text.is_empty() {
                    ui.ctx().copy_text(text);
                }
            }
        }

        if focused {
            let app_cursor = scr.application_cursor();
            let bracketed = scr.bracketed_paste();
            let mut out: Vec<u8> = Vec::new();
            ui.input(|i| {
                for e in &i.events {
                    match e {
                        egui::Event::Text(t) if !t.is_empty() => out.extend_from_slice(t.as_bytes()),
                        egui::Event::Paste(t) => {
                            if bracketed {
                                out.extend_from_slice(format!("\x1b[200~{t}\x1b[201~").as_bytes());
                            } else {
                                out.extend_from_slice(t.as_bytes());
                            }
                        }
                        egui::Event::Ime(egui::ImeEvent::Commit(t)) => out.extend_from_slice(t.as_bytes()),
                        egui::Event::Key { key, pressed: true, modifiers, .. } if !modifiers.command => {
                            if let Some(b) = key_bytes(*key, *modifiers, app_cursor) {
                                out.extend_from_slice(&b);
                            }
                        }
                        _ => {}
                    }
                }
            });
            if !out.is_empty() {
                self.scroll = 0;
                self.sel = None;
                drop(parser);
                let _ = sessions::write(state, id, &out);
                parser = screen.lock().unwrap();
            }
        }
        let scr = parser.screen();

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, BG);
        let (srows, scols) = scr.size();
        for r in 0..srows {
            let mut job = LayoutJob::default();
            let mut run = String::new();
            let mut fmt: Option<TextFormat> = None;
            for c in 0..scols {
                let Some(cell) = scr.cell(r, c) else { continue };
                if cell.is_wide_continuation() {
                    continue;
                }
                let (mut fg, mut bg) = (color(cell.fgcolor(), FG), color(cell.bgcolor(), Color32::TRANSPARENT));
                if cell.inverse() {
                    let f = fg;
                    fg = if bg == Color32::TRANSPARENT { BG } else { bg };
                    bg = f;
                }
                if cell.dim() {
                    fg = fg.gamma_multiply(0.6);
                }
                let f = TextFormat { font_id: font.clone(), color: fg, background: bg, italics: cell.italic(), ..Default::default() };
                if fmt.as_ref() != Some(&f) {
                    if let Some(prev) = fmt.take() {
                        job.append(&run, 0.0, prev);
                        run.clear();
                    }
                    fmt = Some(f);
                }
                let s = cell.contents();
                run.push_str(if s.is_empty() { " " } else { s });
            }
            if let Some(prev) = fmt {
                job.append(&run, 0.0, prev);
            }
            job.wrap.max_width = f32::INFINITY;
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(origin + Vec2::new(0.0, r as f32 * rh), galley, FG);
        }
        if let Some((a, b)) = self.sel.filter(|(a, b)| a != b) {
            let ((r0, c0), (r1, c1)) = ordered(a, b);
            let fill = crate::theme::accent().gamma_multiply(0.35);
            for r in r0.max(0)..=r1.min(srows as i32 - 1) {
                let start = if r == r0 { c0 } else { 0 };
                let end = if r == r1 { c1 + 1 } else { scols };
                let p = origin + Vec2::new(start as f32 * cw, r as f32 * rh);
                painter.rect_filled(Rect::from_min_size(p, Vec2::new(end.saturating_sub(start) as f32 * cw, rh)), 0.0, fill);
            }
        }
        if self.scroll == 0 && !scr.hide_cursor() {
            let (cr, cc) = scr.cursor_position();
            let p = origin + Vec2::new(cc as f32 * cw, cr as f32 * rh);
            let cur = Rect::from_min_size(p, Vec2::new(cw, rh));
            if focused {
                painter.rect_filled(cur, 1.0, crate::theme::accent().gamma_multiply(0.6));
                ui.output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput { rect, cursor_rect: cur, purpose: Default::default(), should_interrupt_composition: false })
                });
            } else {
                painter.rect_stroke(cur, 1.0, (1.0, crate::theme::accent()), egui::StrokeKind::Inside);
            }
        }
        if self.scroll > 0 {
            painter.text(
                rect.right_top() + Vec2::new(-10.0, 8.0),
                egui::Align2::RIGHT_TOP,
                tr!("term.scrolled", n = self.scroll),
                FontId::proportional(11.0),
                crate::theme::waiting(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::replies;

    #[test]
    fn answers_terminal_queries() {
        let p = vt100::Parser::new(10, 40, 0);
        let r = replies(b"x\x1b[>0q\x1b[?u\x1b]7501;?\x07\x1b[c\x1b[6n", p.screen());
        assert_eq!(r, b"\x1bP>|Ani Agent\x1b\\\x1b[?62;22c\x1b[1;1R".to_vec());
        assert!(replies(b"\x1b[31mhello\x1b[2J", p.screen()).is_empty());
    }
}

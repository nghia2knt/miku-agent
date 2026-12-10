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

pub struct TermView {
    pub scroll: usize,
}

impl TermView {
    pub fn new() -> Self {
        Self { scroll: 0 }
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

        let tid = egui::Id::unique(("term", id));
        let resp = ui.interact(rect, tid, Sense::click());
        if resp.clicked() {
            resp.request_focus();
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
                self.scroll = (self.scroll as i64 + lines).clamp(0, 3000) as usize;
            }
        }

        let mut parser = screen.lock().unwrap();
        parser.screen_mut().set_scrollback(self.scroll);
        self.scroll = parser.screen().scrollback();
        let scr = parser.screen();

        if focused {
            let app_cursor = scr.application_cursor();
            let bracketed = scr.bracketed_paste();
            let mut out: Vec<u8> = Vec::new();
            ui.input(|i| {
                for e in &i.events {
                    match e {
                        egui::Event::Text(t) => out.extend_from_slice(t.as_bytes()),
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
                drop(parser);
                let _ = sessions::write(state, id, &out);
                parser = screen.lock().unwrap();
            }
        }
        let scr = parser.screen();

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, BG);
        let origin = rect.min + Vec2::new(6.0, 4.0);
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
        if self.scroll == 0 && !scr.hide_cursor() {
            let (cr, cc) = scr.cursor_position();
            let p = origin + Vec2::new(cc as f32 * cw, cr as f32 * rh);
            let cur = Rect::from_min_size(p, Vec2::new(cw, rh));
            if focused {
                painter.rect_filled(cur, 1.0, Color32::from_rgba_unmultiplied(57, 197, 187, 150));
                ui.output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput { rect, cursor_rect: cur, purpose: Default::default(), should_interrupt_composition: false })
                });
            } else {
                painter.rect_stroke(cur, 1.0, (1.0, Color32::from_rgb(57, 197, 187)), egui::StrokeKind::Inside);
            }
        }
        if self.scroll > 0 {
            painter.text(
                rect.right_top() + Vec2::new(-10.0, 8.0),
                egui::Align2::RIGHT_TOP,
                format!("↑ {} dòng · cuộn xuống để quay lại", self.scroll),
                FontId::proportional(11.0),
                Color32::from_rgb(255, 176, 32),
            );
        }
    }
}

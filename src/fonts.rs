use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

const PROPORTIONAL: &[&str] = &["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/Supplemental/Arial.ttf"];
const MONOSPACE: &[&str] = &["/System/Library/Fonts/SFNSMono.ttf", "/System/Library/Fonts/Monaco.ttf"];
const FALLBACK: &[&str] = &[
    "/System/Library/Fonts/SFNSMono.ttf",
    "/System/Library/Fonts/Apple Symbols.ttf",
    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
];

fn load_first(defs: &mut FontDefinitions, name: &str, paths: &[&str]) -> Option<String> {
    let bytes = paths.iter().find_map(|p| std::fs::read(p).ok())?;
    defs.font_data.insert(name.to_string(), Arc::new(FontData::from_owned(bytes)));
    Some(name.to_string())
}

pub fn install(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let sans = load_first(&mut defs, "sys-sans", PROPORTIONAL);
    let mono = load_first(&mut defs, "sys-mono", MONOSPACE);
    let fallbacks: Vec<String> = FALLBACK
        .iter()
        .enumerate()
        .filter_map(|(i, p)| load_first(&mut defs, &format!("sys-fallback-{i}"), &[p]))
        .collect();

    for (family, primary) in [(FontFamily::Proportional, sans), (FontFamily::Monospace, mono)] {
        let list = defs.families.entry(family).or_default();
        if let Some(p) = primary {
            list.insert(0, p);
        }
        list.extend(fallbacks.iter().cloned());
    }
    ctx.set_fonts(defs);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::FontId;

    #[test]
    fn covers_vietnamese_and_terminal_symbols() {
        let sample = "ăâđêôơưĂÂĐÊÔƠƯàảãáạằẳẵắặầẩẫấậèẻẽéẹềểễếệìỉĩíịòỏõóọồổỗốộờởỡớợùủũúụừửữứựỳỷỹýỵ⏺✻⎿⏵⏸─│┌┐└┘├┤╭╮╰╯█▌▐░▒▓●○◐◑✓✗✔✘↑↓←→⌘⇧⏎…·⚡🖥＋";
        let ctx = egui::Context::default();
        install(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        for fid in [FontId::proportional(12.0), FontId::monospace(12.0)] {
            let missing: String = ctx.fonts_mut(|f| sample.chars().filter(|c| !f.has_glyph(&fid, *c)).collect());
            assert!(missing.is_empty(), "{:?} missing: {missing}", fid.family);
        }
    }
}

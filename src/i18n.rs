use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, RwLock};

pub const DEFAULT: &str = "en";

struct Catalog {
    code: String,
    map: HashMap<String, String>,
}

static CURRENT: LazyLock<RwLock<Arc<Catalog>>> = LazyLock::new(|| RwLock::new(Arc::new(build(DEFAULT))));
static GENERATION: AtomicU64 = AtomicU64::new(0);
static AVATAR: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new(DEFAULT_AVATAR.to_string()));

pub const DEFAULT_AVATAR: &str = "Miku";

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct LangFile {
    pub name: String,
    pub strings: BTreeMap<String, String>,
}

#[macro_export]
macro_rules! tr {
    ($k:expr) => {
        $crate::i18n::t($k)
    };
    ($k:expr, $($n:ident = $v:expr),+ $(,)?) => {
        $crate::i18n::fill(&$crate::i18n::t($k), &[$((stringify!($n), &$v as &dyn std::fmt::Display)),+])
    };
}

pub fn fill(text: &str, vars: &[(&str, &dyn std::fmt::Display)]) -> String {
    vars.iter().fold(text.to_string(), |acc, (k, v)| acc.replace(&format!("{{{k}}}"), &v.to_string()))
}

pub fn dir() -> PathBuf {
    crate::sessions::app_dir().join("lang")
}

pub fn file_path(code: &str) -> PathBuf {
    dir().join(format!("{code}.yaml"))
}

fn builtin(code: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match code {
        "en" => Some(EN),
        "vi" => Some(VI),
        _ => None,
    }
}

pub fn is_builtin(code: &str) -> bool {
    builtin(code).is_some()
}

fn builtin_name(code: &str) -> Option<&'static str> {
    match code {
        "en" => Some("English"),
        "vi" => Some("Tiếng Việt"),
        _ => None,
    }
}

pub fn builtin_value(code: &str, key: &str) -> Option<&'static str> {
    builtin(code)?.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

pub fn english(key: &str) -> &'static str {
    builtin_value("en", key).unwrap_or("")
}

pub fn keys() -> impl Iterator<Item = &'static str> {
    EN.iter().map(|(k, _)| *k)
}

pub fn read_file(code: &str) -> Option<LangFile> {
    let text = std::fs::read_to_string(file_path(code)).ok()?;
    serde_yaml::from_str(&text).ok()
}

fn build_with(code: &str, file: Option<LangFile>) -> Catalog {
    let mut map: HashMap<String, String> = EN.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if code != "en" {
        for (k, v) in builtin(code).unwrap_or(&[]) {
            map.insert(k.to_string(), v.to_string());
        }
    }
    for (k, v) in file.map(|f| f.strings).unwrap_or_default() {
        if !v.trim().is_empty() {
            map.insert(k, v);
        }
    }
    Catalog { code: code.to_string(), map }
}

fn build(code: &str) -> Catalog {
    build_with(code, read_file(code))
}

pub fn set_language(code: &str) {
    let code = if code.trim().is_empty() { DEFAULT } else { code.trim() };
    *CURRENT.write().unwrap() = Arc::new(build(code));
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn reload() {
    set_language(&current());
}

pub fn current() -> String {
    CURRENT.read().unwrap().code.clone()
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

pub fn set_avatar_name(name: &str) {
    let name = if name.trim().is_empty() { DEFAULT_AVATAR } else { name.trim() };
    *AVATAR.write().unwrap() = name.to_string();
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn avatar_name() -> String {
    AVATAR.read().unwrap().clone()
}

pub fn t(key: &str) -> String {
    let raw = CURRENT.read().unwrap().map.get(key).cloned().unwrap_or_else(|| key.to_string());
    if !raw.contains("{avatar}") && !raw.contains("{AVATAR}") {
        return raw;
    }
    let name = avatar_name();
    raw.replace("{avatar}", &name).replace("{AVATAR}", &name.to_uppercase())
}

pub fn options(key: &str) -> Vec<String> {
    t(key).split('|').filter(|s| !s.trim().is_empty()).map(str::to_string).collect()
}

pub fn valid_code(code: &str) -> bool {
    !code.is_empty() && code.len() <= 16 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn languages() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = ["en", "vi"].iter().map(|c| (c.to_string(), builtin_name(c).unwrap_or(c).to_string())).collect();
    let mut found: Vec<(String, String)> = std::fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().map(|x| x != "yaml").unwrap_or(true) {
                return None;
            }
            let code = p.file_stem()?.to_string_lossy().to_string();
            valid_code(&code).then_some(code)
        })
        .map(|code| {
            let name = read_file(&code).map(|f| f.name).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| code.clone());
            (code, name)
        })
        .collect();
    found.sort();
    for (code, name) in found {
        match out.iter_mut().find(|(c, _)| *c == code) {
            Some(slot) => slot.1 = name,
            None => out.push((code, name)),
        }
    }
    out
}

pub fn save_file(code: &str, file: &LangFile) -> Result<PathBuf, String> {
    if !valid_code(code) {
        return Err(format!("invalid language code: {code}"));
    }
    let path = file_path(code);
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let body = serde_yaml::to_string(file).map_err(|e| e.to_string())?;
    let header = "# Ani Agent language file. Edit in the app (Settings → 🌐 Language) or here.\n# Empty values fall back to English. Keep {placeholders} ({avatar} = avatar name, {you} = how you are called); separate alternative mood lines with |.\n";
    std::fs::write(&path, format!("{header}{body}")).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn new_language(code: &str, name: &str) -> Result<PathBuf, String> {
    if !valid_code(code) {
        return Err(t("lang.invalid_code"));
    }
    if is_builtin(code) || file_path(code).exists() {
        return Err(tr!("lang.exists", code = code));
    }
    let strings = keys().map(|k| (k.to_string(), String::new())).collect();
    let name = if name.trim().is_empty() { code.to_string() } else { name.trim().to_string() };
    save_file(code, &LangFile { name, strings })
}

const EN: &[(&str, &str)] = &[
    ("tray.open", "Open main window"),
    ("tray.chat", "Toggle {avatar} chat  (⌘⇧M)"),
    ("tray.new", "New session…"),
    ("tray.settings", "Settings…"),
    ("tray.sound", "Sound when done"),
    ("tray.notify", "macOS notifications"),
    ("tray.avatar", "Change avatar image…"),
    ("tray.avatar_reset", "Default avatar image"),
    ("tray.size", "Avatar size"),
    ("tray.size_s", "Small"),
    ("tray.size_m", "Medium"),
    ("tray.size_l", "Large"),
    ("tray.recenter", "Move avatar to the screen corner"),
    ("tray.quit", "Quit Ani Agent"),
    ("tray.tooltip", "Ani Agent — click: main window · right-click: menu"),
    ("status.starting", "starting"),
    ("status.idle", "ready"),
    ("status.working", "running"),
    ("status.needs_input", "needs you"),
    ("status.done", "done"),
    ("status.exited", "exited"),
    ("detail.thinking", "Thinking…"),
    ("detail.waiting", "Claude is waiting for you"),
    ("detail.exited", "Exited"),
    ("detail.starting", "Starting Claude…"),
    ("detail.ready", "Ready for a prompt"),
    ("session.dir_missing", "Folder does not exist: {path}"),
    ("session.exited_code", "Claude exited (code {code})"),
    ("session.exited", "The session has exited, please start a new one"),
    ("hook.needs_you", "Claude needs you"),
    ("hook.asks_you", "Claude has a question for you"),
    ("hook.needs_permission", "Claude wants permission to use {tool}"),
    ("hook.say_waiting", "{label} is waiting for you: {msg}"),
    ("hook.notify_waiting", "🟡 {label} needs you"),
    ("hook.say_done", "{label} is done! ✨"),
    ("hook.notify_done", "✅ {label} is done"),
    ("hook.trust", "Claude asks: do you trust this folder? Press 1 or Enter to accept"),
    ("hook.terminal_prompt", "Claude is asking in the terminal — see the screen below"),
    ("hook.not_ready", "Claude isn't ready yet — see the terminal screen below"),
    ("hook.interrupted", "Stopped (interrupt)"),
    ("feed.todo_done", "{done}/{total} done"),
    ("feed.in_path", "in {path}"),
    ("feed.image", "[image]"),
    ("feed.interrupted", "Stopped by request"),
    ("term.scrolled", "↑ {n} lines · scroll down to return"),
    ("chat.ctx_tip", "Context used (of the usable window before auto-compact)"),
    ("term.copy", "Copy"),
    ("term.select_all", "Select all"),
    ("ask.title", "{AVATAR} needs your answer"),
    ("ask.multi", "Pick any"),
    ("ask.single", "Pick one"),
    ("ask.other", "Other…"),
    ("ask.other_hint", "Type your own answer"),
    ("ask.submit", "Send answer"),
    ("ask.terminal", "Answer in terminal"),
    ("ask.missing", "Answer every question first"),
    ("trust.title", "Trust this folder?"),
    ("trust.body", "Claude Code will be able to read, edit and run files here. Only trust folders you know."),
    ("trust.yes", "Trust folder"),
    ("trust.no", "Exit"),
    ("trust.keys", "1 trust · 2 exit"),
    ("perm.title", "{AVATAR} wants to use {tool}"),
    ("perm.plan_title", "{AVATAR} has a plan — approve it?"),
    ("perm.allow", "Allow"),
    ("perm.always", "Always allow"),
    ("perm.always_tip", "Also adds: {rules}"),
    ("perm.deny", "Deny"),
    ("perm.feedback_hint", "Tell {avatar} what to do instead (optional)"),
    ("perm.plan_approve", "Approve"),
    ("perm.plan_auto", "Approve + auto-accept edits"),
    ("perm.plan_keep", "Keep planning"),
    ("perm.keys", "1 allow · 2 always · 3 deny / type feedback · ⌘⏎ allow"),
    ("perm.plan_keys", "1 approve · 2 auto-accept edits · 3 keep planning / type feedback"),
    ("ask.keys", "↑↓ move · Space or 1–9 pick · Tab next question · Enter next / send · ⌘⏎ send"),
    ("mood.you", "boss"),
    ("mood.and", "and"),
    ("mood.tails", ""),
    ("mood.doing.bash", "running commands"),
    ("mood.doing.edit", "editing code"),
    ("mood.doing.read", "reading code"),
    ("mood.doing.search", "digging through code"),
    ("mood.doing.web", "looking things up"),
    ("mood.doing.skill", "using a skill"),
    ("mood.doing.agent", "asking a sub-agent"),
    ("mood.doing.todo", "planning"),
    ("mood.doing.ticket", "reading the ticket"),
    ("mood.doing.tool", "calling a tool"),
    ("mood.doing.think", "thinking"),
    ("mood.idle.night", "It's late, {you} — get some rest, we'll code tomorrow 🌙|Still up, {you}? I'll keep watch, go to sleep 😴"),
    ("mood.idle.morning", "Good morning, {you} ☀ Which ticket are we doing today?|Morning! Give me something to work on ✨"),
    ("mood.idle.noon", "Had lunch yet, {you}? We'll keep going after 🍱|Lunchtime and I'm free — toss anything my way"),
    ("mood.idle.evening", "Still at it this evening, {you}? 😆 Need anything?|I'm free — want me to review something?"),
    ("mood.idle.day", "I'm free, click me to hand out work ✨|No sessions yet, I'm waiting for you~|Bug fixes or features today, {you}?"),
    ("mood.wait.many", "{n} sessions are waiting for your approval: {all} 🙏|{You}, {all} are all waiting for your answer"),
    ("mood.wait.one", "I need your approval for {x} 🙏|{You}, {x} is waiting for a permission click|{x} has a question for you, could you take a look?|I'm stuck on {x}, please approve it for me"),
    ("mood.wait.also_one", ", I'm still working on {y}|, meanwhile I'm still handling {y}"),
    ("mood.wait.also_many", ", I'm still working on {y}|, the others are still running fine"),
    ("mood.busy.many", "Running {all} in parallel for you 💪|{n} things at once: {all}, hang on a sec|My hands are full with {all}"),
    ("mood.busy.long", "{x} has been running for {m} min, almost there 💪|Still grinding on {x} ({m} min), grab a coffee ☕"),
    ("mood.busy.one", "I'm {a} for {x}|Working on {x}, {a} for a moment|{x}: {a}, give me a sec ✍"),
    ("mood.busy.done_one", ", and {d} is done ✅|, {d} is already done"),
    ("mood.busy.done_many", ", the other {n} are done ✅|, finished {all} too"),
    ("mood.done.all", "All done! Finished {all} 🎉|Everything's done, {you} 🎉 {all} all good|Clean sweep: {all}. Please check them ✨"),
    ("mood.done.one", "{x} is done{t} ✅|{x} finished{t}, take a look at the result 🎉|Done with {x}{t}, praise me 😆"),
    ("mood.done.took", " ({m} min)"),
    ("mood.exited", "{x} has exited, close it and open a new one|Claude in {x} quit, right-click to close the session"),
    ("mood.free.many", "{n} sessions are idle, give me more work ✨|Work's done, waiting for you in {x}~|Hands free, what's next?"),
    ("mood.free.one", "Work's done, waiting for you in {x}~|Hands free, what's next?|Anything new for {x}? I'm ready 💙"),
    ("mood.greet", "Hi {you}! ⌘⇧M to chat with me ✨"),
    ("picker.free_ws", "💬 Free workspace"),
    ("picker.other", "📁 Other folder…"),
    ("picker.other_sub", "⌘⇧O · choose in Finder"),
    ("picker.all_word", "all"),
    ("picker.whole", "All of {name}"),
    ("picker.choose_dir", "Choose a folder for the Claude session"),
    ("picker.recent", "🕘 Recent"),
    ("picker.recent_sub", "{n} recently opened folders"),
    ("picker.free", "💬 Free"),
    ("picker.free_sub", "own workspace or any folder"),
    ("picker.settings", "⚙ Configure projects…"),
    ("picker.settings_sub", "add / edit project groups in the main window"),
    ("picker.group_sub", "{n} repos · {path}"),
    ("picker.back", "Back (← / Esc)"),
    ("picker.repo_hint", "↑↓ choose repo · ⏎ open Claude · ← back"),
    ("picker.title", "Choose a project"),
    ("picker.group_hint", "↑↓ choose · ⏎ enter · type to search all repos"),
    ("picker.filter_repo", "Type to filter repos…"),
    ("picker.filter_all", "Type a repo name to search all projects…"),
    ("picker.nothing", "Nothing matches."),
    ("dialog.image", "Image"),
    ("chat.close_confirm", "Press ⌘⇧W again to close session #{slot} {name}"),
    ("chat.collapse", "Collapse (Esc)"),
    ("chat.big", "Main window (⌘O)"),
    ("chat.screen", "Terminal screen (⌘T)"),
    ("chat.new", "＋ New ⌘N"),
    ("chat.pick_send", "Pick a project to send: “{text}”"),
    ("chat.pick_hint", "Pick a project for the new session — type to filter · ↑↓←→ select · ⏎ open · Tab switch group · Esc cancel"),
    ("chat.tools", "{n} tools"),
    ("chat.stop_hint", "⌘. stop"),
    ("chat.reply", "Reply to Claude:"),
    ("input.menu", "↑↓ choose in Claude's menu · ⏎ confirm · or type to message"),
    ("input.chat", "Message Claude…  ⏎ send · ⇧⏎ newline · ⌘/ shortcuts"),
    ("input.new", "Type to start a new session…"),
    ("menu.open_chat", "💬 Open chat"),
    ("menu.open_panel", "⤢ Open main window"),
    ("menu.stop", "⏹ Stop (Esc)"),
    ("menu.rename_hint", "Session name"),
    ("menu.rename", "✎ Rename…"),
    ("menu.reveal", "📂 Show folder in Finder"),
    ("menu.copy_path", "⧉ Copy path"),
    ("menu.vscode", "⌨ Open in VS Code"),
    ("link.tip", "Click: open in VS Code"),
    ("err.vscode", "Cannot open VS Code: {e}"),
    ("menu.close_armed", "✕ Click again to close (Claude is running)"),
    ("menu.close", "✕ Close session"),
    ("err.open_dir", "Cannot open folder: {e}"),
    ("chip.more_tip", "Click: open main window"),
    ("chip.tip", "#{slot} {name} — {status} · right-click: options"),
    ("plan.five", "Current session (5 hours)"),
    ("plan.seven", "Whole week (7 days)"),
    ("plan.reset_at", " · resets {when} ({h}h{m} left)"),
    ("plan.was_reset", "{label}: reset"),
    ("plan.no_data", "{label}: no data yet"),
    ("plan.updated", "Updated {ago} ago · from the Claude Code statusline"),
    ("plan.hint", "Open a session so Claude Code sends usage data"),
    ("card.today", "today {n}"),
    ("card.usage_tip", "{msgs} messages · {sessions} sessions · {rate}/min"),
    ("card.empty", "No sessions yet. Click {avatar} or ⌘⇧M to chat."),
    ("card.new", "＋ New session   ⌘⇧M → ⌘N"),
    ("log.empty", "Nothing here yet. Send Claude something~  (⌘/ shortcuts)"),
    ("log.more_lines", "  … +{n} lines (click)"),
    ("log.running", "└ running…"),
    ("help.title", "Shortcuts"),
    ("help.toggle", "toggle chat (from any app)"),
    ("help.new", "new session (choose a project)"),
    ("help.switch", "switch session"),
    ("help.prevnext", "previous / next session"),
    ("help.esc", "send Esc (stop Claude / cancel a dialog)"),
    ("help.keys", "send keys to the terminal"),
    ("help.screen", "show the terminal screen"),
    ("help.tool", "expand/collapse the last tool"),
    ("help.panel", "main window for this session"),
    ("help.other", "open a session in another folder"),
    ("help.close", "close the current session"),
    ("help.history", "(empty input) prompt history"),
    ("help.esc2", "close the picker / collapse chat"),
    ("help.dismiss", "Press any key to close"),
    ("panel.idle", "✨ {avatar} is free — ⌘T new session · ⌘⇧M chat next to {avatar}"),
    ("panel.new", "＋ New ⌘T"),
    ("panel.settings", "Settings"),
    ("panel.five", "5h: {n} · {rate}/min · reset {at}"),
    ("panel.today", "Today {n} tokens · {m} msg"),
    ("panel.empty", "No session — ⌘T to create one"),
    ("panel.stop", "⏹ Stop"),
    ("tab.projects", "📁 Projects"),
    ("tab.general", "🎛 General"),
    ("tab.language", "🌐 Language"),
    ("tab.appearance", "🎨 Appearance"),
    ("app.avatar", "Avatar"),
    ("app.avatar_image", "Image"),
    ("app.choose_image", "🖼 Choose image…"),
    ("app.default_image", "↺ Default image"),
    ("app.default_label", "(default image)"),
    ("app.size", "Size"),
    ("app.theme", "Color theme"),
    ("app.presets", "Presets"),
    ("app.preview_hint", "Changes preview right away; press 💾 Save to keep them (saved as theme: in config-project.yaml)."),
    ("app.opacity", "Panel opacity"),
    ("app.c.accent", "Accent"),
    ("app.c.background", "Background"),
    ("app.c.text", "Text"),
    ("app.c.muted", "Secondary text"),
    ("app.c.working", "Running"),
    ("app.c.waiting", "Needs you"),
    ("app.c.done", "Done"),
    ("app.c.alert", "Alert / new"),
    ("app.c.special", "Skill / special"),
    ("set.save", "💾 Save"),
    ("set.saved_yaml", "Saved config-project.yaml"),
    ("set.save_failed", "Could not save: {e}"),
    ("set.revert", "↺ Revert"),
    ("set.open_yaml", "📄 Open YAML file"),
    ("set.unsaved", "● unsaved"),
    ("set.welcome", "Hi {you}! First time meeting — let's set things up ✨"),
    ("set.welcome1", "Add the folders that hold your repos — each folder is a project group, its subfolders are repos."),
    ("set.welcome2", "To open a new session just ↑↓ pick a group → ⏎ → ↑↓ pick a repo → ⏎."),
    ("set.welcome3", "Settings live in config-project.yaml in the app data folder, not in the source code."),
    ("set.add_folder", "📁 Add project folder…"),
    ("set.later", "Later"),
    ("set.groups", "Project groups"),
    ("set.groups_hint", "Each group points to a folder; its subfolders are the repos shown in the session picker."),
    ("set.col_color", "Color"),
    ("set.col_name", "Name"),
    ("set.col_folder", "Folder"),
    ("set.col_repo", "Repos"),
    ("set.group_name_hint", "Group name"),
    ("set.browse", "Choose…"),
    ("set.missing", "⚠ missing"),
    ("set.remove_group", "Remove group"),
    ("set.no_groups", "No groups yet — the session picker only has Recent and Free."),
    ("set.pick_repo_dir", "Choose the folder that holds your repos"),
    ("set.add_from_folder", "📁 Add from folder…"),
    ("set.add_row", "＋ Add empty row"),
    ("set.default_group", "PROJECT"),
    ("set.personal", "Personalization"),
    ("set.title_label", "{avatar} calls you"),
    ("set.title_preview", "{You}, I'm done with your task ✨"),
    ("set.example", "e.g. “{text}”"),
    ("set.claude_cmd", "Claude command"),
    ("set.claude_cmd_hint", "Add default flags, e.g. claude --model opus. Applies to sessions opened after saving."),
    ("set.workspace", "Free workspace"),
    ("set.workspace_pick", "Folder for the free workspace"),
    ("set.language", "Language"),
    ("set.avatar_name", "Avatar name"),
    ("set.avatar_name_hint", "Shown on the card, menus and messages. Saved when you leave the field."),
    ("set.language_hint", "Applied right away. Translate or add languages in the 🌐 Language tab."),
    ("set.system", "System"),
    ("set.chat", "Chat box"),
    ("set.chat_terminal", "Terminal mode: show the real terminal in the chat box"),
    ("set.chat_terminal_hint", "Shows Claude Code exactly as in a terminal instead of the chat view; questions, permissions and folder trust are answered in the terminal too (no cards). Toggle quickly with the >_ button in the chat header."),
    ("set.chat_terminal_on", "Chat box now shows the terminal"),
    ("set.chat_terminal_off", "Chat box back to the chat view"),
    ("chat.term_mode", "Terminal mode (toggle)"),
    ("chat.in_panel", "This session is open in the large window"),
    ("set.autostart", "Launch Ani Agent at login"),
    ("set.autostart_hint", "Uses a LaunchAgent: {path}"),
    ("set.autostart_on", "Ani Agent will start at login"),
    ("set.autostart_off", "Ani Agent will not start at login"),
    ("set.autostart_failed", "Could not update the login item: {e}"),
    ("set.notifications", "Notifications"),
    ("set.sound", "Sound when a session is done / needs you"),
    ("set.notify", "macOS notifications (click to open the session)"),
    ("set.files", "App files"),
    ("set.file_project", "Personal config"),
    ("set.file_state", "App state (avatar position, recent folders)"),
    ("set.file_hooks", "{avatar}'s hooks + statusline attached to Claude"),
    ("set.file_lang", "Language files"),
    ("set.open", "Open"),
    ("set.open_data", "📂 Open data folder"),
    ("md.project", "Project {name} — {file}"),
    ("md.create", "💾 Create file"),
    ("md.saved", "Saved {path}"),
    ("md.reload", "↺ Reload"),
    ("md.open_editor", "Open in editor"),
    ("md.unsaved", "● unsaved — save before switching files"),
    ("md.no_file", "no file yet"),
    ("md.hint", "Claude reads CLAUDE.md when a session starts — edits here apply to sessions opened afterwards."),
    ("md.placeholder", "# Instructions for Claude\n\n- Code rules…"),
    ("items.hint_skill", "Skill = a folder with SKILL.md; Claude uses it when the description matches the request."),
    ("items.hint_agent", "Subagent = an .md file with name/description/tools frontmatter."),
    ("items.hint_command", "Slash command = an .md file; call it with /file-name in Claude."),
    ("items.filter", "Filter {what}…"),
    ("items.rescan", "↻ Rescan"),
    ("items.folder", "📂 Folder"),
    ("items.new_hint", "new-{what}-name"),
    ("items.create", "＋ Create {what}"),
    ("items.exists", "{path} already exists"),
    ("items.created", "Created {what} {name}"),
    ("items.create_failed", "Could not create: {e}"),
    ("items.tpl_skill_desc", "Short description of when Claude should use this skill"),
    ("items.tpl_skill_body", "Step-by-step instructions for Claude…"),
    ("items.tpl_agent_desc", "When to delegate work to this agent"),
    ("items.tpl_agent_body", "You are an agent specialized in…"),
    ("items.tpl_cmd_desc", "What this command does"),
    ("items.tpl_cmd_body", "Prompt content. Use $ARGUMENTS to receive arguments."),
    ("cs.readonly", "Read-only here so the file can't get corrupted — edit it in an editor. {avatar} never edits this file; its hooks and statusline are attached through a separate --settings."),
    ("cs.unreadable", "Cannot read settings.json"),
    ("cs.env_tip", "Only variable names are shown, not values"),
    ("cs.plugins", "🧩 Enabled plugins ({n})"),
    ("cs.hooks", "🪝 Hooks ({n} events)"),
    ("cs.avatar", "Added by {avatar} (only for sessions opened in the app)"),
    ("mcp.hint", "Only name, type and command/URL are shown — no env or headers (they may hold tokens). Add a server: claude mcp add …"),
    ("mcp.empty", "   (empty)"),
    ("lang.title", "Translations"),
    ("lang.hint", "Pick a language to translate. Empty fields fall back to English. Mood lines: separate alternatives with |, keep {placeholders}."),
    ("lang.edit", "Edit"),
    ("lang.new_code", "code, e.g. ja"),
    ("lang.new_name", "display name, e.g. 日本語"),
    ("lang.add", "＋ Add language"),
    ("lang.added", "Added {name} — translate it below"),
    ("lang.invalid_code", "The code may only contain letters, digits, - or _"),
    ("lang.exists", "Language {code} already exists"),
    ("lang.name", "Name"),
    ("lang.filter", "Filter keys or text…"),
    ("lang.missing_only", "Untranslated only"),
    ("lang.progress", "{done}/{total} translated"),
    ("lang.saved", "Saved {path}"),
    ("lang.open_folder", "📂 Language folder"),
    ("lang.use", "Use this language"),
    ("lang.in_use", "✓ in use"),
    ("lang.col_key", "Key"),
    ("lang.col_en", "English"),
    ("lang.col_text", "Translation"),
];

const VI: &[(&str, &str)] = &[
    ("tray.open", "Mở giao diện lớn"),
    ("tray.chat", "Bật/tắt chat {avatar}  (⌘⇧M)"),
    ("tray.new", "Session mới…"),
    ("tray.settings", "Cài đặt…"),
    ("tray.sound", "Âm thanh khi xong"),
    ("tray.notify", "Thông báo macOS"),
    ("tray.avatar", "Đổi ảnh avatar…"),
    ("tray.avatar_reset", "Ảnh avatar mặc định"),
    ("tray.size", "Kích thước avatar"),
    ("tray.size_s", "Nhỏ"),
    ("tray.size_m", "Vừa"),
    ("tray.size_l", "Lớn"),
    ("tray.recenter", "Đưa avatar về góc màn hình"),
    ("tray.quit", "Thoát Ani Agent"),
    ("tray.tooltip", "Ani Agent — click: giao diện lớn · chuột phải: menu"),
    ("status.starting", "khởi động"),
    ("status.idle", "sẵn sàng"),
    ("status.working", "đang chạy"),
    ("status.needs_input", "cần bạn"),
    ("status.done", "xong"),
    ("status.exited", "đã thoát"),
    ("detail.thinking", "Đang suy nghĩ…"),
    ("detail.waiting", "Claude đang chờ bạn"),
    ("detail.exited", "Đã thoát"),
    ("detail.starting", "Đang khởi động Claude…"),
    ("detail.ready", "Sẵn sàng nhận prompt"),
    ("session.dir_missing", "Thư mục không tồn tại: {path}"),
    ("session.exited_code", "Claude đã thoát (code {code})"),
    ("session.exited", "Session đã thoát, hãy tạo session mới"),
    ("hook.needs_you", "Claude cần bạn"),
    ("hook.asks_you", "Claude có câu hỏi cho bạn"),
    ("hook.needs_permission", "Claude xin quyền dùng {tool}"),
    ("hook.say_waiting", "{label} đang chờ bạn nè: {msg}"),
    ("hook.notify_waiting", "🟡 {label} cần bạn"),
    ("hook.say_done", "{label} xong rồi nè! ✨"),
    ("hook.notify_done", "✅ {label} xong rồi"),
    ("hook.trust", "Claude hỏi: có tin tưởng thư mục này không? Bấm 1 hoặc Enter để đồng ý"),
    ("hook.terminal_prompt", "Claude đang hỏi trong terminal — xem màn hình bên dưới"),
    ("hook.not_ready", "Claude chưa sẵn sàng — xem màn hình terminal bên dưới"),
    ("hook.interrupted", "Đã dừng (interrupt)"),
    ("feed.todo_done", "{done}/{total} xong"),
    ("feed.in_path", "trong {path}"),
    ("feed.image", "[ảnh]"),
    ("feed.interrupted", "Đã dừng theo yêu cầu"),
    ("term.scrolled", "↑ {n} dòng · cuộn xuống để quay lại"),
    ("chat.ctx_tip", "Context đã dùng (trên phần dùng được trước khi auto-compact)"),
    ("term.copy", "Copy"),
    ("term.select_all", "Chọn tất cả"),
    ("ask.title", "{AVATAR} cần {you} trả lời"),
    ("ask.multi", "Chọn nhiều"),
    ("ask.single", "Chọn một"),
    ("ask.other", "Khác…"),
    ("ask.other_hint", "Tự nhập câu trả lời"),
    ("ask.submit", "Gửi câu trả lời"),
    ("ask.terminal", "Trả lời trong terminal"),
    ("ask.missing", "Hãy trả lời hết các câu hỏi"),
    ("trust.title", "Tin tưởng thư mục này?"),
    ("trust.body", "Claude Code sẽ được đọc, sửa và chạy file ở đây. Chỉ tin thư mục bạn biết rõ."),
    ("trust.yes", "Tin tưởng"),
    ("trust.no", "Thoát"),
    ("trust.keys", "1 tin tưởng · 2 thoát"),
    ("perm.title", "{AVATAR} xin quyền dùng {tool}"),
    ("perm.plan_title", "{AVATAR} đã lên kế hoạch — duyệt nhé?"),
    ("perm.allow", "Cho phép"),
    ("perm.always", "Luôn cho phép"),
    ("perm.always_tip", "Thêm quyền: {rules}"),
    ("perm.deny", "Từ chối"),
    ("perm.feedback_hint", "Bảo {avatar} làm cách khác (không bắt buộc)"),
    ("perm.plan_approve", "Duyệt"),
    ("perm.plan_auto", "Duyệt + tự chấp nhận sửa file"),
    ("perm.plan_keep", "Lên kế hoạch tiếp"),
    ("perm.keys", "1 cho phép · 2 luôn cho phép · 3 từ chối / nhập góp ý · ⌘⏎ cho phép"),
    ("perm.plan_keys", "1 duyệt · 2 tự chấp nhận sửa file · 3 lên kế hoạch tiếp / nhập góp ý"),
    ("ask.keys", "↑↓ di chuyển · Space hoặc 1–9 chọn · Tab câu tiếp · Enter tiếp / gửi · ⌘⏎ gửi"),
    ("mood.you", "anh"),
    ("mood.and", "và"),
    ("mood.tails", " nè {you}| ạ| nha| nè"),
    ("mood.doing.bash", "chạy lệnh"),
    ("mood.doing.edit", "sửa code"),
    ("mood.doing.read", "đọc code"),
    ("mood.doing.search", "lục code"),
    ("mood.doing.web", "tra cứu"),
    ("mood.doing.skill", "dùng skill"),
    ("mood.doing.agent", "nhờ agent phụ"),
    ("mood.doing.todo", "lên kế hoạch"),
    ("mood.doing.ticket", "đọc ticket"),
    ("mood.doing.tool", "gọi tool"),
    ("mood.doing.think", "suy nghĩ"),
    ("mood.idle.night", "Khuya rồi á {you}, nghỉ sớm đi mai code tiếp nha 🌙|Giờ này còn thức hả {you}… em canh cho, {you} ngủ đi 😴"),
    ("mood.idle.morning", "Chào buổi sáng {you} ☀ Hôm nay mình làm ticket nào đây ạ?|Sáng rồi nè, {you} giao việc cho em đi ✨"),
    ("mood.idle.noon", "{You} ăn trưa chưa? Ăn xong mình làm tiếp nha 🍱|Trưa rồi, em rảnh nè, có gì cứ quăng cho em ạ"),
    ("mood.idle.evening", "Tối rồi mà vẫn chăm thế {you} 😆 Cần em làm gì không?|Em đang rảnh, {you} có muốn em review gì không ạ?"),
    ("mood.idle.day", "Em đang rảnh nè, click em để giao việc nha ✨|Chưa có session nào, em ngồi đợi {you} nè~|Hôm nay mình fix bug hay làm feature đây {you}?"),
    ("mood.wait.many", "Có {n} session đang chờ {you} duyệt: {all} ạ 🙏|{You} ơi, {all} đều đang đợi {you} trả lời nè"),
    ("mood.wait.one", "Em đang cần {you} duyệt cho {x} ạ 🙏|{You} ơi, {x} đang chờ {you} bấm quyền nè|{x} hỏi {you} một câu, {you} xem giúp em với ạ|Em kẹt ở {x} rồi, {you} duyệt giúp em nha"),
    ("mood.wait.also_one", ", {y} em vẫn đang làm tiếp ạ|, trong lúc đó em vẫn lo {y} nha"),
    ("mood.wait.also_many", ", {y} em vẫn đang làm tiếp ạ|, mấy cái kia em vẫn chạy bình thường"),
    ("mood.busy.many", "Em đang chạy song song {all} cho {you} nè 💪|{n} việc cùng lúc luôn: {all}, {you} đợi em xíu nha|Em bận tay quá, đang lo {all} ạ"),
    ("mood.busy.long", "{x} chạy {m} phút rồi, sắp xong rồi {you} ơi 💪|Em vẫn đang cày {x} nè ({m} phút), {you} pha ly cà phê đợi em nha ☕"),
    ("mood.busy.one", "Em đang {a} cho {x} nè {you}|Đang xử lý {x} cho {you}, em {a} xíu ạ|{x}: em đang {a}, đợi em chút nha ✍"),
    ("mood.busy.done_one", ", còn {d} xong rồi ạ ✅|, {d} thì done rồi nha"),
    ("mood.busy.done_many", ", {n} cái kia done rồi ạ ✅|, xong {all} rồi nha"),
    ("mood.done.all", "Tất cả done rồi ạ! Xong {all} rồi nha {you} 🎉|Xong hết rồi {you} ơi 🎉 {all} đều ổn rồi ạ|Done sạch sẽ: {all}. {You} check giúp em nha ✨"),
    ("mood.done.one", "Xong {x} rồi nha {you}{t} ✅|{x} done rồi ạ{t}, {you} xem kết quả giúp em 🎉|Em làm xong {x} rồi nè{t}, khen em đi 😆"),
    ("mood.done.took", " ({m} phút)"),
    ("mood.exited", "{x} thoát mất rồi {you} ơi, đóng nó đi rồi mở lại nha|Claude ở {x} tắt rồi ạ, chuột phải để đóng session nha"),
    ("mood.free.many", "{n} session đang rảnh, {you} giao thêm việc cho em nha ✨|Em xong việc rồi, ngồi chờ {you} ở {x} nè~|Rảnh tay rồi ạ, {you} muốn em làm gì tiếp?"),
    ("mood.free.one", "Em xong việc rồi, ngồi chờ {you} ở {x} nè~|Rảnh tay rồi ạ, {you} muốn em làm gì tiếp?|Có gì mới cho {x} không {you}? Em sẵn sàng rồi 💙"),
    ("mood.greet", "Chào {you}! ⌘⇧M để chat với em nha ✨"),
    ("picker.free_ws", "💬 Workspace tự do"),
    ("picker.other", "📁 Thư mục khác…"),
    ("picker.other_sub", "⌘⇧O · chọn bằng Finder"),
    ("picker.all_word", "toàn bộ"),
    ("picker.whole", "Toàn bộ {name}"),
    ("picker.choose_dir", "Chọn thư mục cho session Claude"),
    ("picker.recent", "🕘 Gần đây"),
    ("picker.recent_sub", "{n} thư mục mở gần nhất"),
    ("picker.free", "💬 Tự do"),
    ("picker.free_sub", "workspace riêng hoặc chọn thư mục bất kỳ"),
    ("picker.settings", "⚙ Cấu hình dự án…"),
    ("picker.settings_sub", "thêm / sửa nhóm dự án trong giao diện lớn"),
    ("picker.group_sub", "{n} repo · {path}"),
    ("picker.back", "Quay lại (← / Esc)"),
    ("picker.repo_hint", "↑↓ chọn repo · ⏎ mở Claude · ← quay lại"),
    ("picker.title", "Chọn dự án"),
    ("picker.group_hint", "↑↓ chọn · ⏎ vào · gõ để tìm mọi repo"),
    ("picker.filter_repo", "Gõ để lọc repo…"),
    ("picker.filter_all", "Gõ tên repo để tìm trong mọi dự án…"),
    ("picker.nothing", "Không có gì khớp."),
    ("dialog.image", "Ảnh"),
    ("chat.close_confirm", "Nhấn ⌘⇧W lần nữa để đóng session #{slot} {name}"),
    ("chat.collapse", "Thu gọn (Esc)"),
    ("chat.big", "Giao diện lớn (⌘O)"),
    ("chat.screen", "Màn hình terminal (⌘T)"),
    ("chat.new", "＋ Mới ⌘N"),
    ("chat.pick_send", "Chọn dự án để gửi: “{text}”"),
    ("chat.pick_hint", "Chọn dự án cho session mới — gõ để lọc · ↑↓←→ chọn · ⏎ mở · Tab đổi nhóm · Esc huỷ"),
    ("chat.tools", "{n} tool"),
    ("chat.stop_hint", "⌘. dừng"),
    ("chat.reply", "Trả lời Claude:"),
    ("input.menu", "↑↓ chọn trong menu Claude · ⏎ xác nhận · hoặc gõ để nhắn"),
    ("input.chat", "Nhắn cho Claude…  ⏎ gửi · ⇧⏎ xuống dòng · ⌘/ phím tắt"),
    ("input.new", "Nhắn để mở session mới…"),
    ("menu.open_chat", "💬 Mở chat"),
    ("menu.open_panel", "⤢ Mở giao diện lớn"),
    ("menu.stop", "⏹ Dừng (Esc)"),
    ("menu.rename_hint", "Tên session"),
    ("menu.rename", "✎ Đổi tên…"),
    ("menu.reveal", "📂 Mở thư mục trong Finder"),
    ("menu.copy_path", "⧉ Copy đường dẫn"),
    ("menu.vscode", "⌨ Mở bằng VS Code"),
    ("link.tip", "Click: mở bằng VS Code"),
    ("err.vscode", "Không mở được VS Code: {e}"),
    ("menu.close_armed", "✕ Bấm lần nữa để đóng (Claude đang chạy)"),
    ("menu.close", "✕ Đóng session"),
    ("err.open_dir", "Không mở được thư mục: {e}"),
    ("chip.more_tip", "Click: mở giao diện lớn"),
    ("chip.tip", "#{slot} {name} — {status} · chuột phải: tuỳ chọn"),
    ("plan.five", "Session hiện tại (5 giờ)"),
    ("plan.seven", "Cả tuần (7 ngày)"),
    ("plan.reset_at", " · reset {when} (còn {h}h{m})"),
    ("plan.was_reset", "{label}: đã reset"),
    ("plan.no_data", "{label}: chưa có dữ liệu"),
    ("plan.updated", "Cập nhật {ago} trước · từ statusline Claude Code"),
    ("plan.hint", "Mở 1 session để Claude Code gửi số liệu usage về"),
    ("card.today", "hôm nay {n}"),
    ("card.usage_tip", "{msgs} message · {sessions} session · {rate}/phút"),
    ("card.empty", "Chưa có session nào. Click {avatar} hoặc ⌘⇧M để chat."),
    ("card.new", "＋ Session mới   ⌘⇧M → ⌘N"),
    ("log.empty", "Chưa có gì ở session này. Nhắn gì đó cho Claude nha~  (⌘/ phím tắt)"),
    ("log.more_lines", "  … +{n} dòng (click)"),
    ("log.running", "└ đang chạy…"),
    ("help.title", "Phím tắt"),
    ("help.toggle", "bật/tắt chat (ở bất kỳ app nào)"),
    ("help.new", "session mới (chọn dự án)"),
    ("help.switch", "chuyển session"),
    ("help.prevnext", "session trước / sau"),
    ("help.esc", "gửi Esc (dừng Claude / huỷ hộp thoại)"),
    ("help.keys", "gửi phím vào terminal"),
    ("help.screen", "xem màn hình terminal"),
    ("help.tool", "mở/đóng chi tiết tool cuối"),
    ("help.panel", "giao diện lớn ở session này"),
    ("help.other", "mở session ở thư mục khác"),
    ("help.close", "đóng session hiện tại"),
    ("help.history", "(ô trống) lịch sử prompt"),
    ("help.esc2", "đóng picker / thu gọn chat"),
    ("help.dismiss", "Nhấn phím bất kỳ để đóng"),
    ("panel.idle", "✨ {avatar} đang rảnh — ⌘T tạo session · ⌘⇧M chat cạnh {avatar}"),
    ("panel.new", "＋ Mới ⌘T"),
    ("panel.settings", "Cài đặt"),
    ("panel.five", "5h: {n} · {rate}/phút · reset {at}"),
    ("panel.today", "Hôm nay {n} token · {m} msg"),
    ("panel.empty", "Chưa có session — ⌘T để tạo"),
    ("panel.stop", "⏹ Dừng"),
    ("tab.projects", "📁 Dự án"),
    ("tab.general", "🎛 Chung"),
    ("tab.language", "🌐 Ngôn ngữ"),
    ("tab.appearance", "🎨 Giao diện"),
    ("app.avatar", "Avatar"),
    ("app.avatar_image", "Ảnh"),
    ("app.choose_image", "🖼 Chọn ảnh…"),
    ("app.default_image", "↺ Ảnh mặc định"),
    ("app.default_label", "(ảnh mặc định)"),
    ("app.size", "Kích thước"),
    ("app.theme", "Màu giao diện"),
    ("app.presets", "Mẫu có sẵn"),
    ("app.preview_hint", "Xem trước ngay; bấm 💾 Lưu để giữ lại (lưu ở mục theme: trong config-project.yaml)."),
    ("app.opacity", "Độ đục khung"),
    ("app.c.accent", "Màu chủ đạo"),
    ("app.c.background", "Nền"),
    ("app.c.text", "Chữ"),
    ("app.c.muted", "Chữ phụ"),
    ("app.c.working", "Đang chạy"),
    ("app.c.waiting", "Cần bạn"),
    ("app.c.done", "Xong"),
    ("app.c.alert", "Báo / mới"),
    ("app.c.special", "Skill / đặc biệt"),
    ("set.save", "💾 Lưu"),
    ("set.saved_yaml", "Đã lưu config-project.yaml"),
    ("set.save_failed", "Không lưu được: {e}"),
    ("set.revert", "↺ Hoàn tác"),
    ("set.open_yaml", "📄 Mở file YAML"),
    ("set.unsaved", "● chưa lưu"),
    ("set.welcome", "Chào {you}! Lần đầu gặp nhau, mình cài đặt chút nha ✨"),
    ("set.welcome1", "Thêm các thư mục chứa repo của bạn — mỗi thư mục là một nhóm dự án, các thư mục con bên trong là repo."),
    ("set.welcome2", "Khi mở session mới chỉ cần ↑↓ chọn nhóm → ⏎ → ↑↓ chọn repo → ⏎."),
    ("set.welcome3", "Cấu hình nằm trong config-project.yaml ở thư mục dữ liệu của app, không nằm trong source code."),
    ("set.add_folder", "📁 Thêm thư mục dự án…"),
    ("set.later", "Để sau"),
    ("set.groups", "Nhóm dự án"),
    ("set.groups_hint", "Mỗi nhóm trỏ tới một thư mục; các thư mục con là repo hiện trong bộ chọn session."),
    ("set.col_color", "Màu"),
    ("set.col_name", "Tên"),
    ("set.col_folder", "Thư mục"),
    ("set.col_repo", "Repo"),
    ("set.group_name_hint", "Tên nhóm"),
    ("set.browse", "Chọn…"),
    ("set.missing", "⚠ không có"),
    ("set.remove_group", "Xoá nhóm"),
    ("set.no_groups", "Chưa có nhóm nào — bộ chọn session chỉ có Gần đây và Tự do."),
    ("set.pick_repo_dir", "Chọn thư mục chứa repo"),
    ("set.add_from_folder", "📁 Thêm từ thư mục…"),
    ("set.add_row", "＋ Thêm dòng trống"),
    ("set.default_group", "DỰ ÁN"),
    ("set.personal", "Cá nhân hoá"),
    ("set.title_label", "{avatar} gọi bạn là"),
    ("set.title_preview", "{You} ơi, em xong việc cho {you} rồi nè ✨"),
    ("set.example", "ví dụ: “{text}”"),
    ("set.claude_cmd", "Lệnh chạy Claude"),
    ("set.claude_cmd_hint", "Thêm cờ mặc định, ví dụ: claude --model opus. Áp dụng cho session mở sau khi lưu."),
    ("set.workspace", "Workspace tự do"),
    ("set.workspace_pick", "Thư mục cho workspace tự do"),
    ("set.language", "Ngôn ngữ"),
    ("set.avatar_name", "Tên avatar"),
    ("set.avatar_name_hint", "Hiện trên card, menu và câu thoại. Lưu khi rời ô nhập."),
    ("set.language_hint", "Áp dụng ngay. Dịch hoặc thêm ngôn ngữ ở tab 🌐 Ngôn ngữ."),
    ("set.system", "Hệ thống"),
    ("set.chat", "Khung chat"),
    ("set.chat_terminal", "Chế độ terminal: hiện terminal thật trong khung chat"),
    ("set.chat_terminal_hint", "Hiện Claude Code y như trong terminal thay vì giao diện chat; câu hỏi, xin quyền và tin tưởng thư mục cũng trả lời ngay trong terminal (không hiện card). Bật tắt nhanh bằng nút >_ trên đầu khung chat."),
    ("set.chat_terminal_on", "Khung chat đã chuyển sang terminal"),
    ("set.chat_terminal_off", "Khung chat đã về giao diện chat"),
    ("chat.term_mode", "Chế độ terminal (bật/tắt)"),
    ("chat.in_panel", "Session này đang mở ở cửa sổ lớn"),
    ("set.autostart", "Khởi động Ani Agent cùng hệ thống"),
    ("set.autostart_hint", "Dùng LaunchAgent: {path}"),
    ("set.autostart_on", "Ani Agent sẽ tự mở khi đăng nhập"),
    ("set.autostart_off", "Ani Agent sẽ không tự mở khi đăng nhập"),
    ("set.autostart_failed", "Không cập nhật được mục khởi động: {e}"),
    ("set.notifications", "Thông báo"),
    ("set.sound", "Âm thanh khi session xong / cần bạn"),
    ("set.notify", "Thông báo macOS (bấm vào để mở session)"),
    ("set.files", "File của app"),
    ("set.file_project", "Cấu hình cá nhân"),
    ("set.file_state", "Trạng thái app (vị trí avatar, thư mục gần đây)"),
    ("set.file_hooks", "Hook + statusline {avatar} gắn vào Claude"),
    ("set.file_lang", "File ngôn ngữ"),
    ("set.open", "Mở"),
    ("set.open_data", "📂 Mở thư mục dữ liệu"),
    ("md.project", "Dự án {name} — {file}"),
    ("md.create", "💾 Tạo file"),
    ("md.saved", "Đã lưu {path}"),
    ("md.reload", "↺ Đọc lại"),
    ("md.open_editor", "Mở trong editor"),
    ("md.unsaved", "● chưa lưu — lưu trước khi đổi file"),
    ("md.no_file", "chưa có file"),
    ("md.hint", "Claude đọc CLAUDE.md khi bắt đầu session — sửa ở đây áp dụng cho session mở sau."),
    ("md.placeholder", "# Hướng dẫn cho Claude\n\n- Quy tắc code…"),
    ("items.hint_skill", "Skill = thư mục có SKILL.md; Claude tự dùng khi mô tả khớp yêu cầu."),
    ("items.hint_agent", "Subagent = file .md có frontmatter name/description/tools."),
    ("items.hint_command", "Slash command = file .md; gọi bằng /tên-file trong Claude."),
    ("items.filter", "Lọc {what}…"),
    ("items.rescan", "↻ Quét lại"),
    ("items.folder", "📂 Thư mục"),
    ("items.new_hint", "tên-{what}-mới"),
    ("items.create", "＋ Tạo {what}"),
    ("items.exists", "{path} đã tồn tại"),
    ("items.created", "Đã tạo {what} {name}"),
    ("items.create_failed", "Không tạo được: {e}"),
    ("items.tpl_skill_desc", "Mô tả ngắn khi nào Claude nên dùng skill này"),
    ("items.tpl_skill_body", "Hướng dẫn từng bước cho Claude…"),
    ("items.tpl_agent_desc", "Khi nào nên giao việc cho agent này"),
    ("items.tpl_agent_body", "Bạn là agent chuyên…"),
    ("items.tpl_cmd_desc", "Lệnh này làm gì"),
    ("items.tpl_cmd_body", "Nội dung prompt. Dùng $ARGUMENTS để nhận tham số."),
    ("cs.readonly", "Chỉ đọc ở đây để không làm hỏng file — sửa bằng editor. {avatar} không sửa file này; hook và statusline của {avatar} gắn qua --settings riêng."),
    ("cs.unreadable", "Không đọc được settings.json"),
    ("cs.env_tip", "Chỉ hiện tên biến, không hiện giá trị"),
    ("cs.plugins", "🧩 Plugin đang bật ({n})"),
    ("cs.hooks", "🪝 Hooks ({n} sự kiện)"),
    ("cs.avatar", "{avatar} gắn thêm (chỉ cho session mở trong app)"),
    ("mcp.hint", "Chỉ hiện tên, loại và lệnh/URL — không hiện env hay header (có thể chứa token). Thêm server: claude mcp add …"),
    ("mcp.empty", "   (trống)"),
    ("lang.title", "Bản dịch"),
    ("lang.hint", "Chọn ngôn ngữ để dịch. Ô để trống sẽ dùng tiếng Anh. Câu thoại: các phương án cách nhau bằng |, giữ nguyên các {placeholders}."),
    ("lang.edit", "Sửa"),
    ("lang.new_code", "mã, vd: ja"),
    ("lang.new_name", "tên hiển thị, vd: 日本語"),
    ("lang.add", "＋ Thêm ngôn ngữ"),
    ("lang.added", "Đã thêm {name} — dịch ở bảng bên dưới"),
    ("lang.invalid_code", "Mã chỉ gồm chữ, số, - hoặc _"),
    ("lang.exists", "Ngôn ngữ {code} đã có"),
    ("lang.name", "Tên"),
    ("lang.filter", "Lọc theo khoá hoặc nội dung…"),
    ("lang.missing_only", "Chỉ hiện chưa dịch"),
    ("lang.progress", "đã dịch {done}/{total}"),
    ("lang.saved", "Đã lưu {path}"),
    ("lang.open_folder", "📂 Thư mục ngôn ngữ"),
    ("lang.use", "Dùng ngôn ngữ này"),
    ("lang.in_use", "✓ đang dùng"),
    ("lang.col_key", "Khoá"),
    ("lang.col_en", "Tiếng Anh"),
    ("lang.col_text", "Bản dịch"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn placeholders(s: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut rest = s;
        while let Some(a) = rest.find('{') {
            let Some(b) = rest[a..].find('}') else { break };
            out.insert(rest[a..a + b + 1].to_lowercase());
            rest = &rest[a + b + 1..];
        }
        out
    }

    #[test]
    fn builtin_tables_match() {
        let en: HashSet<&str> = EN.iter().map(|(k, _)| *k).collect();
        let vi: HashSet<&str> = VI.iter().map(|(k, _)| *k).collect();
        assert_eq!(en.len(), EN.len(), "duplicate key in EN");
        assert_eq!(vi.len(), VI.len(), "duplicate key in VI");
        assert_eq!(en, vi);
        for (k, v) in VI {
            let mut want = placeholders(english(k));
            let mut got = placeholders(v);
            want.remove("{you}");
            got.remove("{you}");
            assert_eq!(got, want, "placeholders differ for {k}");
        }
    }

    #[test]
    fn catalog_layers() {
        assert_eq!(build_with("en", None).map["tray.quit"], "Quit Ani Agent");
        assert_eq!(build_with("vi", None).map["tray.quit"], "Thoát Ani Agent");
        let file = LangFile {
            name: "Test".into(),
            strings: [("tray.quit".to_string(), "Salir".to_string()), ("tray.open".to_string(), " ".to_string())].into_iter().collect(),
        };
        let c = build_with("es", Some(file));
        assert_eq!(c.map["tray.quit"], "Salir");
        assert_eq!(c.map["tray.open"], "Open main window");
    }

    #[test]
    fn fills_placeholders() {
        assert_eq!(fill("{a} and {b} and {a}", &[("a", &1), ("b", &"x")]), "1 and x and 1");
        assert!(valid_code("pt-BR") && !valid_code("../x") && !valid_code(""));
    }
}

mod config;
mod feed;
mod fonts;
mod hooks;
mod mood;
mod notify;
mod plan;
mod platform;
mod projects;
mod sessions;
mod settings;
mod term;
mod transcript;
mod ui;
mod usage;

use eframe::egui;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::{Arc, Mutex};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use ui::{Cmd, CmdQueue, MikuApp};

struct Shell {
    app: MikuApp,
    tray: Option<TrayIcon>,
    _hotkeys: Option<GlobalHotKeyManager>,
    title: Option<String>,
    pinned: u32,
}

impl eframe::App for Shell {
    fn clear_color(&self, v: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(v)
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.pinned < 3 {
            platform::pin_windows();
            self.pinned += 1;
        }
        self.app.ui(ui, frame);
        if self.title != self.app.tray_title {
            self.title = self.app.tray_title.clone();
            if let Some(t) = &self.tray {
                t.set_title(self.title.as_deref());
            }
        }
    }
}

fn build_tray(state: &sessions::AppState) -> Option<TrayIcon> {
    let cfg = state.config.lock().unwrap().clone();
    let menu = Menu::new();
    let items: Vec<Box<dyn tray_icon::menu::IsMenuItem>> = vec![
        Box::new(MenuItem::with_id("open", "Mở giao diện lớn", true, None)),
        Box::new(MenuItem::with_id("chat", "Bật/tắt chat Miku  (⌘⇧M)", true, None)),
        Box::new(MenuItem::with_id("new", "Session mới…", true, None)),
        Box::new(MenuItem::with_id("settings", "Cài đặt…", true, None)),
        Box::new(PredefinedMenuItem::separator()),
        Box::new(CheckMenuItem::with_id("sound", "Âm thanh khi xong", true, cfg.sound, None)),
        Box::new(CheckMenuItem::with_id("notify", "Thông báo macOS", true, cfg.notify, None)),
        Box::new(PredefinedMenuItem::separator()),
        Box::new(MenuItem::with_id("avatar", "Đổi ảnh avatar…", true, None)),
        Box::new(MenuItem::with_id("avatar_reset", "Ảnh avatar mặc định", true, None)),
        Box::new(Submenu::with_items(
            "Kích thước avatar",
            true,
            &[
                &MenuItem::with_id("size_s", "Nhỏ", true, None),
                &MenuItem::with_id("size_m", "Vừa", true, None),
                &MenuItem::with_id("size_l", "Lớn", true, None),
            ],
        )
        .ok()?),
        Box::new(MenuItem::with_id("recenter", "Đưa avatar về góc màn hình", true, None)),
        Box::new(PredefinedMenuItem::separator()),
        Box::new(MenuItem::with_id("quit", "Thoát Miku Agent", true, None)),
    ];
    for it in &items {
        menu.append(it.as_ref()).ok()?;
    }
    let img = image::load_from_memory(include_bytes!("../assets/tray.png")).ok()?.to_rgba8();
    let icon = tray_icon::Icon::from_rgba(img.as_raw().clone(), img.width(), img.height()).ok()?;
    TrayIconBuilder::new()
        .with_id("main")
        .with_icon(icon)
        .with_tooltip("Miku Agent — click: giao diện lớn · chuột phải: menu")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()
}

fn main() -> eframe::Result {
    let state = sessions::AppState::new();
    if let Err(e) = hooks::write_settings(&state.settings_path) {
        eprintln!("cannot write hook settings: {e}");
    }
    if let Err(e) = hooks::start_server(state.clone()) {
        eprintln!("cannot start hook server: {e}");
    }
    sessions::restore(&state);
    hooks::start_watcher(state.clone());

    let scale = state.config.lock().unwrap().avatar_scale as f32;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Miku")
            .with_inner_size(ui::COMPACT * scale)
            .with_decorations(false)
            .with_transparent(true)
            .with_has_shadow(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false),
        ..Default::default()
    };

    eframe::run_native(
        "Miku Agent",
        options,
        Box::new(move |cc| {
            platform::setup();
            let ctx = cc.egui_ctx.clone();
            ctx.set_zoom_factor(scale);
            ctx.set_visuals(egui::Visuals::dark());
            fonts::install(&ctx);
            let cmds: CmdQueue = Arc::new(Mutex::new(Vec::new()));

            let c = ctx.clone();
            state.set_waker(move || c.request_repaint());

            let (q, c) = (cmds.clone(), ctx.clone());
            MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
                let cmd = match e.id.as_ref() {
                    "open" => Some(Cmd::OpenPanel),
                    "chat" => Some(Cmd::ToggleChat),
                    "new" => Some(Cmd::NewSession),
                    "settings" => Some(Cmd::OpenSettings),
                    "quit" => Some(Cmd::Quit),
                    "avatar" => Some(Cmd::ChangeAvatar),
                    "avatar_reset" => Some(Cmd::ResetAvatar),
                    "size_s" => Some(Cmd::Scale(0.8)),
                    "size_m" => Some(Cmd::Scale(1.0)),
                    "size_l" => Some(Cmd::Scale(1.25)),
                    "recenter" => Some(Cmd::Recenter),
                    _ => None,
                };
                let toggle = match e.id.as_ref() {
                    "sound" => Some(Cmd::Sound),
                    "notify" => Some(Cmd::Notify),
                    _ => None,
                };
                if let Some(cmd) = cmd.or(toggle) {
                    q.lock().unwrap().push(cmd);
                    c.request_repaint();
                }
            })));
            let (q, c) = (cmds.clone(), ctx.clone());
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    q.lock().unwrap().push(Cmd::OpenPanel);
                    c.request_repaint();
                }
            }));
            let (q, c) = (cmds.clone(), ctx.clone());
            notify::init(move |sid| {
                q.lock().unwrap().push(Cmd::OpenSession(sid));
                c.request_repaint();
            });
            let hotkeys = GlobalHotKeyManager::new().ok();
            if let Some(m) = &hotkeys {
                let _ = m.register(HotKey::new(Some(Modifiers::META | Modifiers::SHIFT), Code::KeyM));
            }
            let (q, c) = (cmds.clone(), ctx.clone());
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if e.state() == HotKeyState::Pressed {
                    q.lock().unwrap().push(Cmd::ToggleChat);
                    c.request_repaint();
                }
            }));

            let tray = build_tray(&state);
            let app = MikuApp::new(state.clone(), cmds, &ctx);
            Ok(Box::new(Shell { app, tray, _hotkeys: hotkeys, title: None, pinned: 0 }))
        }),
    )
}

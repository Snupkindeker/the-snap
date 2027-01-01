#![windows_subsystem = "windows"]

#[allow(dead_code)]
mod icon;

use std::ffi::c_void;
use std::process::Command;
use std::time::{Duration, Instant};

use egui_overlay::{start, EguiOverlay};
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use serde::{Deserialize, Serialize};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuId, MenuItem},
    TrayIcon, TrayIconBuilder,
};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, GetWindowLongPtrW, HICON, MessageBoxW, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE,
    HWND_NOTOPMOST, HWND_TOPMOST, MB_ICONINFORMATION, MB_OK, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MINIMIZE, SW_RESTORE, WM_NCLBUTTONDOWN, WM_SETICON,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

const WS_POPUP: u32 = 0x8000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;

const REG_PATH: &str = "Software\\the-snap";
const REG_VALUE: &str = "Apps";
const RUN_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "TheSnap";

const DEFAULT_ACCENT: egui::Color32 = egui::Color32::from_rgb(
    icon::DEFAULT_ACCENT[0],
    icon::DEFAULT_ACCENT[1],
    icon::DEFAULT_ACCENT[2],
);

// ---------- конфиг ----------

#[derive(Deserialize, Serialize, Clone, Default)]
struct AppEntry {
    #[serde(default)]
    name: String,
    #[serde(default)]
    command: String,
}

fn default_anim_speed() -> f32 { 0.25 }
fn default_accent() -> String { "#7064F0".into() }
fn default_ui_scale() -> f32 { 1.0 }

#[derive(Deserialize, Serialize)]
struct AppConfig {
    #[serde(default)]
    apps: Vec<AppEntry>,
    #[serde(default = "default_anim_speed")]
    anim_speed: f32,
    #[serde(default = "default_accent")]
    accent: String,
    #[serde(default = "default_ui_scale")]
    ui_scale: f32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            apps: Vec::new(),
            anim_speed: default_anim_speed(),
            accent: default_accent(),
            ui_scale: default_ui_scale(),
        }
    }
}

// ---------- цвета ----------

fn parse_hex_color(input: &str) -> Option<egui::Color32> {
    let s = input.trim().trim_start_matches('#');
    if !s.is_ascii() { return None; }
    let b = |t: &str| u8::from_str_radix(t, 16).ok();
    match s.len() {
        3 => Some(egui::Color32::from_rgb(b(&s[0..1])? * 17, b(&s[1..2])? * 17, b(&s[2..3])? * 17)),
        6 => Some(egui::Color32::from_rgb(b(&s[0..2])?, b(&s[2..4])?, b(&s[4..6])?)),
        8 => Some(egui::Color32::from_rgba_unmultiplied(b(&s[0..2])?, b(&s[2..4])?, b(&s[4..6])?, b(&s[6..8])?)),
        _ => None,
    }
}

fn lerp_color(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    egui::Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}
fn lighten(c: egui::Color32, t: f32) -> egui::Color32 { lerp_color(c, egui::Color32::WHITE, t) }
fn darken(c: egui::Color32, t: f32) -> egui::Color32 { lerp_color(c, egui::Color32::BLACK, t) }
fn with_alpha(c: egui::Color32, a: u8) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn apply_theme(ctx: &egui::Context, acc: egui::Color32) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = lerp_color(egui::Color32::from_rgb(16, 16, 24), acc, 0.10);
    v.window_fill = lerp_color(egui::Color32::from_rgb(16, 16, 24), acc, 0.10);
    v.extreme_bg_color = lerp_color(egui::Color32::from_rgb(12, 12, 18), acc, 0.08);
    v.faint_bg_color = lerp_color(egui::Color32::from_rgb(20, 20, 30), acc, 0.08);
    v.widgets.noninteractive.bg_fill = lerp_color(egui::Color32::from_rgb(22, 22, 34), acc, 0.10);
    v.widgets.inactive.bg_fill = darken(acc, 0.70);
    v.widgets.hovered.bg_fill = darken(acc, 0.48);
    v.widgets.active.bg_fill = acc;
    v.widgets.open.bg_fill = darken(acc, 0.58);
    v.selection.bg_fill = acc;
    v.selection.stroke = egui::Stroke::new(1.0_f32, lighten(acc, 0.6));
    v.hyperlink_color = lighten(acc, 0.3);
    v.warn_fg_color = egui::Color32::from_rgb(255, 190, 90);
    v.error_fg_color = egui::Color32::from_rgb(255, 110, 120);
    ctx.set_visuals(v);
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    fonts.font_data.insert(
        "noto_sans".to_owned(),
        egui::FontData::from_static(
            include_bytes!("../assets/fonts/NotoSans-Regular.ttf")
        ),
    );

    fonts.font_data.insert(
        "noto_sans_bold".to_owned(),
        egui::FontData::from_static(
            include_bytes!("../assets/fonts/NotoSans-Bold.ttf")
        ),
    );

    fonts.families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, "noto_sans".to_owned());

    fonts.families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, "noto_sans_bold".to_owned());

    fonts.families
        .get_mut(&egui::FontFamily::Monospace)
        .unwrap()
        .insert(0, "noto_sans".to_owned());

    ctx.set_fonts(fonts);
}

// ---------- утилиты ----------

fn trace(msg: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("the-snap.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{:?} {}", std::time::SystemTime::now(), msg);
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn draw_gradient_line(
    painter: &egui::Painter,
    from: egui::Pos2,
    to: egui::Pos2,
    c_from: egui::Color32,
    c_to: egui::Color32,
    width: f32,
) {
    let dir = to - from;
    let len = dir.length();
    if len < 0.01 { return; }
    let n = egui::vec2(-dir.y, dir.x) / len * (width * 0.5);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(from + n, c_from);
    mesh.colored_vertex(from - n, c_from);
    mesh.colored_vertex(to + n, c_to);
    mesh.colored_vertex(to - n, c_to);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(egui::Shape::mesh(mesh));
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------- реестр: конфиг ----------

fn registry_load() -> Option<AppConfig> {
    unsafe {
        let subkey = wide(REG_PATH);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, PWSTR::null(),
            REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, None, &mut hkey, None,
        ).is_err() {
            return None;
        }
        let name = wide(REG_VALUE);
        let mut bytes: u32 = 0;
        let status = RegQueryValueExW(hkey, PCWSTR(name.as_ptr()), None, None, None, Some(&mut bytes));
        if status.is_err() || bytes == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; bytes as usize];
        let status = RegQueryValueExW(hkey, PCWSTR(name.as_ptr()), None, None, Some(buf.as_mut_ptr()), Some(&mut bytes));
        let _ = RegCloseKey(hkey);
        if status.is_err() { return None; }
        let units: Vec<u16> = buf[..bytes as usize]
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        toml::from_str(String::from_utf16_lossy(&units).trim_end_matches('\0')).ok()
    }
}

fn registry_save(config: &AppConfig) -> bool {
    let Ok(text) = toml::to_string(config) else { return false };
    unsafe {
        let subkey = wide(REG_PATH);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, PWSTR::null(),
            REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, None, &mut hkey, None,
        ).is_err() {
            return false;
        }
        let name = wide(REG_VALUE);
        let data = wide(&text);
        let bytes: &[u8] = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
        let status = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
        status.is_ok()
    }
}

fn autostart_enabled() -> bool {
    unsafe {
        let subkey = wide(RUN_PATH);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, PWSTR::null(),
            REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, None, &mut hkey, None,
        ).is_err() {
            return false;
        }
        let name = wide(RUN_VALUE);
        let mut bytes: u32 = 0;
        let ok = RegQueryValueExW(hkey, PCWSTR(name.as_ptr()), None, None, None, Some(&mut bytes)).is_ok()
            && bytes > 0;
        let _ = RegCloseKey(hkey);
        ok
    }
}

fn set_autostart(enable: bool) -> bool {
    unsafe {
        let subkey = wide(RUN_PATH);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, PWSTR::null(),
            REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, None, &mut hkey, None,
        ).is_err() {
            return false;
        }
        let name = wide(RUN_VALUE);
        let status = if enable {
            let Ok(exe) = std::env::current_exe() else {
                let _ = RegCloseKey(hkey);
                return false;
            };
            let cmd = format!("\"{}\"", exe.display());
            let data = wide(&cmd);
            let bytes: &[u8] = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
            RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes))
        } else {
            RegDeleteValueW(hkey, PCWSTR(name.as_ptr()))
        };
        let _ = RegCloseKey(hkey);
        status.is_ok() || (!enable && status.0 == 2)
    }
}

fn load_config() -> AppConfig {
    if let Some(cfg) = registry_load() {
        return cfg;
    }
    let mut paths = vec![std::path::PathBuf::from("config.toml")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("config.toml"));
        }
    }
    for path in &paths {
        if let Ok(s) = std::fs::read_to_string(path) {
            if let Ok(mut cfg) = toml::from_str::<AppConfig>(&s) {
                cfg.accent = default_accent();
                let _ = registry_save(&cfg);
                let _ = std::fs::remove_file(path);
                return cfg;
            }
        }
    }
    let cfg = AppConfig {
        apps: vec![
            AppEntry { name: "Explorer".into(), command: "explorer.exe".into() },
            AppEntry { name: "Notepad".into(), command: "notepad.exe".into() },
            AppEntry { name: "PowerShell".into(), command: "powershell.exe".into() },
        ],
        ..Default::default()
    };
    let _ = registry_save(&cfg);
    cfg
}

// ---------- окно / Win32 ----------

fn set_taskbar_visible(hwnd_ptr: *mut c_void, show: bool) {
    unsafe {
        let hwnd = HWND(hwnd_ptr);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new_style = if show {
            (style & !(WS_EX_TOOLWINDOW.0 as isize)) | (WS_EX_APPWINDOW.0 as isize)
        } else {
            (style & !(WS_EX_APPWINDOW.0 as isize)) | (WS_EX_TOOLWINDOW.0 as isize)
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style);
        let _ = SetWindowPos(hwnd, HWND::default(), 0, 0, 0, 0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn set_borderless(hwnd_ptr: *mut c_void) {
    unsafe {
        let hwnd = HWND(hwnd_ptr);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let new_style = (style & !0x00CF_0000) | WS_POPUP | WS_VISIBLE;
        SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);
        let _ = SetWindowPos(hwnd, HWND::default(), 0, 0, 0, 0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn set_window_topmost(hwnd_ptr: *mut c_void, topmost: bool) {
    unsafe {
        let hwnd = HWND(hwnd_ptr);
        let insert_after = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Холст egui = фактический фреймбуфер / ppp: текстура всегда 1:1 с экраном.
fn sync_screen(gb: &egui_window_glfw_passthrough::GlfwBackend, ctx: &egui::Context) {
    let (fw, fh) = gb.window.get_framebuffer_size();
    let ppp = ctx.pixels_per_point();
    ctx.input_mut(|i| {
        i.screen_rect = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(fw as f32 / ppp, fh as f32 / ppp),
        );
    });
}

// ---------- иконки ----------

fn make_icon(acc: egui::Color32) -> tray_icon::Icon {
    tray_icon::Icon::from_rgba(icon::icon_rgba(32, [acc.r(), acc.g(), acc.b()]), 32, 32).expect("icon")
}

// ---------- элементы шапки ----------

#[derive(Clone, Copy)]
enum TitleButton { Minimize, Maximize, Restore, Close }

fn titlebar_button(ui: &mut egui::Ui, rect: egui::Rect, id: egui::Id, kind: TitleButton) -> bool {
    let response = ui.interact(rect, id, egui::Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        let bg = if matches!(kind, TitleButton::Close) {
            egui::Color32::from_rgb(232, 17, 35)
        } else {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 32)
        };
        let rounding = if matches!(kind, TitleButton::Close) {
            egui::Rounding { ne: 10.0, ..Default::default() }
        } else {
            egui::Rounding::ZERO
        };
        painter.rect_filled(rect, rounding, bg);
    }
    let stroke = egui::Stroke::new(1.4_f32, egui::Color32::from_rgb(230, 230, 240));
    let c = rect.center();
    match kind {
        TitleButton::Minimize => {
            painter.line_segment([egui::pos2(c.x - 5.0, c.y), egui::pos2(c.x + 5.0, c.y)], stroke);
        }
        TitleButton::Maximize => {
            painter.rect_stroke(egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0)), 0.0, stroke);
        }
        TitleButton::Restore => {
            painter.rect_stroke(egui::Rect::from_min_size(egui::pos2(c.x - 5.0, c.y - 3.0), egui::vec2(8.0, 8.0)), 0.0, stroke);
            painter.rect_stroke(egui::Rect::from_min_size(egui::pos2(c.x - 3.0, c.y - 5.0), egui::vec2(8.0, 8.0)), 0.0, stroke);
        }
        TitleButton::Close => {
            painter.line_segment([egui::pos2(c.x - 5.0, c.y - 5.0), egui::pos2(c.x + 5.0, c.y + 5.0)], stroke);
            painter.line_segment([egui::pos2(c.x - 5.0, c.y + 5.0), egui::pos2(c.x + 5.0, c.y - 5.0)], stroke);
        }
    }
    response.clicked()
}

// ---------- приложение ----------

#[derive(PartialEq, Clone, Copy)]
enum Mode { Flower, Settings }

struct SnapApp {
    config: AppConfig,
    visible: bool,
    anim: f32,
    selected: Option<usize>,
    mode: Mode,
    autostart: bool,
    color_input: String,
    settings_initialized: bool,
    settings_maximized: bool,
    settings_restore_rect: Option<(i32, i32, i32, i32)>,
    settings_size: (i32, i32),
    window_initialized: bool,
    saved_at: f64,
    last_hotkey_at: Instant,
    last_rect: Option<(i32, i32, i32, i32)>,
    last_passthrough: Option<bool>,
    win_icons: Vec<HICON>,
    _hotkey_manager: GlobalHotKeyManager,
    toggle_hotkey_id: u32,
    _tray: TrayIcon,
    tray_toggle_id: MenuId,
    tray_settings_id: MenuId,
    tray_quit_id: MenuId,
    fonts_initialized: bool,
}

impl SnapApp {
    fn new() -> Self {
        let config = load_config();
        let accent = parse_hex_color(&config.accent).unwrap_or(DEFAULT_ACCENT);
        let color_input = config.accent.clone();
        let autostart = autostart_enabled();
        if autostart {
            let _ = set_autostart(true);
        }

        let hotkey_manager = GlobalHotKeyManager::new().expect("Не удалось создать менеджер горячих клавиш");
        let toggle_hotkey = HotKey::new(Some(Modifiers::ALT), Code::KeyX);
        let toggle_hotkey_id = toggle_hotkey.id();
        if hotkey_manager.register(toggle_hotkey).is_err() {
            unsafe {
                MessageBoxW(
                    HWND::default(),
                    w!("The Snap уже запущен. Вторая копия не нужна: иконка живёт в трее, панель открывается по Alt+X."),
                    w!("The Snap"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            std::process::exit(0);
        }

        let menu = Menu::new();
        let toggle_item = MenuItem::new("Показать / скрыть панель", true, None);
        let settings_item = MenuItem::new("Открыть окно настроек", true, None);
        let quit_item = MenuItem::new("Выйти из the-snap", true, None);
        let tray_toggle_id = toggle_item.id().clone();
        let tray_settings_id = settings_item.id().clone();
        let tray_quit_id = quit_item.id().clone();
        let _ = menu.append(&toggle_item);
        let _ = menu.append(&settings_item);
        let _ = menu.append(&quit_item);
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon(make_icon(accent))
            .with_tooltip("The Snap")
            .build()
            .expect("Не удалось создать трей-иконку");

        Self {
            config,
            visible: false,
            anim: 0.0,
            selected: None,
            mode: Mode::Flower,
            autostart,
            color_input,
            settings_initialized: false,
            settings_maximized: false,
            settings_restore_rect: None,
            settings_size: (0, 0),
            window_initialized: false,
            saved_at: -100.0,
            last_hotkey_at: Instant::now(),
            last_rect: None,
            last_passthrough: None,
            win_icons: Vec::new(),
            _hotkey_manager: hotkey_manager,
            toggle_hotkey_id,
            _tray: tray,
            tray_toggle_id,
            tray_settings_id,
            tray_quit_id,
            fonts_initialized: false,
        }
    }

    fn accent_color(&self) -> egui::Color32 {
        parse_hex_color(&self.config.accent).unwrap_or(DEFAULT_ACCENT)
    }

    fn save_config(&self) {
        let _ = registry_save(&self.config);
    }

    fn launch_app(&self, index: usize) {
        if let Some(app) = self.config.apps.get(index) {
            if app.command.trim().is_empty() { return; }
            if let Err(e) = Command::new(&app.command).spawn() {
                trace(&format!("launch failed: {} ({})", app.name, e));
            }
        }
    }

    fn set_window_icon(&mut self, hwnd_ptr: *mut c_void, acc: egui::Color32) {
        unsafe {
            let hwnd = HWND(hwnd_ptr);
            let mut fresh = Vec::new();
            for (size, slot) in [(32u32, 0usize), (64u32, 1usize)] {
                let rgba = icon::icon_rgba(size, [acc.r(), acc.g(), acc.b()]);
                let bgra: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
                let stride = ((size + 15) / 16) * 2;
                let and_mask = vec![0u8; (stride * size) as usize];
                if let Ok(hicon) = CreateIcon(
                    HINSTANCE::default(), size as i32, size as i32, 1, 32,
                    and_mask.as_ptr(), bgra.as_ptr(),
                ) {
                    if !hicon.is_invalid() {
                        let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(slot), LPARAM(hicon.0 as isize));
                        fresh.push(hicon);
                    }
                }
            }
            for old in self.win_icons.drain(..) {
                let _ = DestroyIcon(old);
            }
            self.win_icons = fresh;
        }
    }

    fn refresh_icons(&mut self, gb: &mut egui_window_glfw_passthrough::GlfwBackend) {
        let acc = self.accent_color();
        if let Ok(i) = tray_icon::Icon::from_rgba(icon::icon_rgba(32, [acc.r(), acc.g(), acc.b()]), 32, 32) {
            let _ = self._tray.set_icon(Some(i));
        }
        let ptr = gb.window.get_win32_window() as *mut c_void;
        self.set_window_icon(ptr, acc);
    }

    fn set_passthrough_cached(&mut self, gb: &mut egui_window_glfw_passthrough::GlfwBackend, on: bool) {
        if self.last_passthrough != Some(on) {
            gb.set_passthrough(on);
            self.last_passthrough = Some(on);
        }
    }

    fn toggle_maximize(&mut self, gb: &mut egui_window_glfw_passthrough::GlfwBackend) {
        let (wx, wy, ww, wh) = gb
            .glfw
            .with_primary_monitor(|_, m| m.map(|m| m.get_workarea()).unwrap_or((0, 0, 1920, 1080)));
        if !self.settings_maximized {
            let pos = gb.window.get_pos();
            let size = gb.window.get_size();
            self.settings_restore_rect = Some((pos.0, pos.1, size.0, size.1));
            gb.window.set_pos(wx, wy);
            gb.window.set_size(ww, wh);
            self.settings_maximized = true;
        } else if let Some((rx, ry, rw, rh)) = self.settings_restore_rect.take() {
            gb.window.set_pos(rx, ry);
            gb.window.set_size(rw, rh);
            self.settings_maximized = false;
        }
        self.last_rect = None;
    }

    fn enter_settings(&mut self, gb: &mut egui_window_glfw_passthrough::GlfwBackend) {
        if self.mode == Mode::Settings {
            unsafe {
                let hwnd = HWND(gb.window.get_win32_window() as *mut c_void);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            return;
        }
        self.mode = Mode::Settings;
        self.visible = false;
        self.anim = 0.0;
        self.selected = None;
        self.settings_initialized = false;
        self.settings_maximized = false;
        self.settings_restore_rect = None;
        self.settings_size = (0, 0);
        let ptr = gb.window.get_win32_window() as *mut c_void;
        set_borderless(ptr);
        set_window_topmost(ptr, false);
        set_taskbar_visible(ptr, true);
        self.set_window_icon(ptr, self.accent_color());
        self.last_rect = None;
    }

    fn exit_settings(&mut self, gb: &mut egui_window_glfw_passthrough::GlfwBackend) {
        self.mode = Mode::Flower;
        self.visible = false;
        self.anim = 0.0;
        self.selected = None;
        self.settings_initialized = false;
        self.settings_maximized = false;
        self.settings_restore_rect = None;
        self.settings_size = (0, 0);
        let ptr = gb.window.get_win32_window() as *mut c_void;
        set_borderless(ptr);
        set_window_topmost(ptr, true);
        set_taskbar_visible(ptr, false);
        self.last_rect = None;
    }
}

impl EguiOverlay for SnapApp {
    fn gui_run(
        &mut self,
        egui_context: &egui::Context,
        _default_gfx_backend: &mut egui_render_three_d::ThreeDBackend,
        glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend,
    ) {
        
        if !self.window_initialized {
            let ptr = glfw_backend.window.get_win32_window() as *mut c_void;

            set_taskbar_visible(ptr, false);
            self.set_window_icon(ptr, self.accent_color());

            // Диагностика графического окна.
            let (window_w, window_h) = glfw_backend.window.get_size();
            let (fb_w, fb_h) = glfw_backend.window.get_framebuffer_size();
            let (scale_x, scale_y) = glfw_backend.window.get_content_scale();
            let transparent = glfw_backend.window.is_framebuffer_transparent();
            let ppp = egui_context.pixels_per_point();

            trace(&format!(
                "GFX_DIAG: window={}x{}, framebuffer={}x{}, content_scale=({:.2},{:.2}), ppp={:.2}, transparent={}",
                window_w, window_h,
                fb_w, fb_h,
                scale_x, scale_y,
                ppp,
                transparent
            ));

            self.window_initialized = true;
        }

        if !self.fonts_initialized {
            setup_fonts(egui_context);
            self.fonts_initialized = true;
        }

        // Масштаб: системный DPI (квантованный) × пользовательский.
        let raw_scale = glfw_backend.window.get_content_scale().0;
        let sys_scale = if raw_scale.is_finite() && raw_scale > 0.1 {
            (raw_scale * 4.0).round() / 4.0
        } else {
            1.0
        };
        let want_ppp = match self.mode {
            Mode::Settings => (sys_scale * self.config.ui_scale.clamp(0.5, 3.0)).clamp(0.5, 4.0),
            Mode::Flower => 1.0,
        };
        if (egui_context.pixels_per_point() - want_ppp).abs() > 0.0001 {
            egui_context.set_pixels_per_point(want_ppp);
            self.last_rect = None;
            self.settings_size = (0, 0);
        }
        apply_theme(egui_context, self.accent_color());

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.tray_quit_id {
                std::process::exit(0);
            } else if event.id == self.tray_settings_id {
                self.enter_settings(glfw_backend);
            } else if event.id == self.tray_toggle_id {
                trace("tray: toggle");
                self.visible = !self.visible;
                if self.visible { self.selected = None; }
            }
        }

        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            trace(&format!("hotkey: id={} state={:?}", event.id(), event.state()));
            if event.id() == self.toggle_hotkey_id
                && event.state() == HotKeyState::Pressed
                && self.mode == Mode::Flower
            {
                let now = Instant::now();
                if now.duration_since(self.last_hotkey_at).as_secs_f64() > 0.25 {
                    self.last_hotkey_at = now;
                    self.visible = !self.visible;
                    if self.visible { self.selected = None; }
                    trace(&format!("visible -> {}", self.visible));
                } else {
                    trace("hotkey: debounced");
                }
            }
        }

        if egui_context.input(|i| i.key_pressed(egui::Key::Escape)) {
            match self.mode {
                Mode::Settings => self.exit_settings(glfw_backend),
                Mode::Flower => self.visible = false,
            }
        }

        match self.mode {
            Mode::Settings => self.draw_settings(egui_context, glfw_backend),
            Mode::Flower => self.draw_flower(egui_context, glfw_backend),
        }
    }
}

impl SnapApp {
    #[allow(non_snake_case)]
    fn draw_flower(
        &mut self,
        egui_context: &egui::Context,
        glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend,
    ) {
        let dt = egui_context.input(|i| i.stable_dt).clamp(0.0, 0.05);
        let speed = self.config.anim_speed.clamp(0.05, 1.0);
        let duration = 0.1375 / speed;
        self.anim = (self.anim + if self.visible { dt } else { -dt } / duration).clamp(0.0, 1.0);
        let p = self.anim;

        // Парковка вместо hide().
        if !self.visible && p <= 0.0 {
            self.selected = None;
            let park = (-32000, -32000, 8, 8);
            if self.last_rect != Some(park) {
                glfw_backend.window.set_pos(park.0, park.1);
                glfw_backend.window.set_size(park.2, park.3);
                self.last_rect = Some(park);
                trace("flower: parked");
            }
            self.set_passthrough_cached(glfw_backend, true);
            egui_context.request_repaint_after(Duration::from_millis(50));
            return;
        }

        let acc = self.accent_color();
        let COL_CIRCLE = darken(acc, 0.55);
        let COL_CIRCLE_HOVER = acc;
        let COL_STROKE = lighten(acc, 0.12);
        let COL_STROKE_HOVER = lighten(acc, 0.78);
        let COL_HUB = lighten(acc, 0.55);
        let COL_ARC = lighten(acc, 0.25);
        let COL_MUTED = lerp_color(acc, egui::Color32::from_rgb(190, 190, 200), 0.62);
        let COL_PANEL = with_alpha(
            lerp_color(egui::Color32::from_rgb(16, 16, 24), acc, 0.12),
            240
        );

        // ppp здесь = 1.0 (см. gui_run), значит логические точки == физические пиксели,
        // а ui_scale вносим вручную множителем s.
        let s = self.config.ui_scale.clamp(0.5, 3.0);

        let (wx, wy, ww, wh) = glfw_backend
            .glfw
            .with_primary_monitor(|_, m| m.map(|m| m.get_workarea()).unwrap_or((0, 0, 1920, 1080)));
        let avail_w = ww as f32;
        let avail_h = wh as f32;
        let radius = (avail_h * 0.55).min(560.0 * s).min(avail_h - 140.0 * s);
        let max_angle = 75.0_f32.to_radians();
        let base_r = 54.0 * s;
        let panel_w = (2.0 * radius * max_angle.sin() + 2.0 * base_r + 48.0 * s).min(avail_w);
        let panel_h = (radius + base_r + 72.0 * s).min(avail_h);
        let phys_w = panel_w.round() as i32;
        let phys_h = panel_h.round() as i32;
        let tx = wx + (ww - phys_w) / 2;
        let ty = wy + wh - phys_h;

        let rect = (tx, ty, phys_w, phys_h);
        if self.last_rect != Some(rect) {
            self.last_rect = Some(rect);
            glfw_backend.window.set_size(phys_w, phys_h);
            glfw_backend.window.set_pos(tx, ty);
            let (ax, ay) = glfw_backend.window.get_pos();
            let (aw, ah) = glfw_backend.window.get_size();
            if (ax - tx).abs() > 1 || (ay - ty).abs() > 1 || (aw - phys_w).abs() > 1 || (ah - phys_h).abs() > 1 {
                glfw_backend.window.set_pos(tx + (tx - ax), ty + (ty - ay));
                glfw_backend.window.set_size(phys_w + (phys_w - aw), phys_h + (phys_h - ah));
                trace(&format!("place: compensated actual=({ax},{ay},{aw}x{ah}) target=({tx},{ty},{phys_w}x{phys_h})"));
            } else {
                trace(&format!("place: ok ({tx},{ty},{phys_w}x{phys_h})"));
            }
        }

        self.set_passthrough_cached(glfw_backend, false);
        sync_screen(glfw_backend, egui_context);

        let screen = egui_context.screen_rect();
        let (w, h) = (screen.width(), screen.height());
        let center = egui::pos2(w * 0.5, h);

        let apps = &self.config.apps;
        let count = apps.len();

        if self.visible && count > 0 {
            let (left, right, enter) = egui_context.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::Enter),
                )
            });
            if left {
                self.selected = Some(self.selected.map_or(count - 1, |s| if s == 0 { count - 1 } else { s - 1 }));
            }
            if right {
                self.selected = Some(self.selected.map_or(0, |s| (s + 1) % count));
            }
            let mut quick: Option<usize> = None;
            egui_context.input(|i| {
                const KEYS: [egui::Key; 9] = [
                    egui::Key::Num1, egui::Key::Num2, egui::Key::Num3,
                    egui::Key::Num4, egui::Key::Num5, egui::Key::Num6,
                    egui::Key::Num7, egui::Key::Num8, egui::Key::Num9,
                ];
                for (k, key) in KEYS.iter().enumerate() {
                    if i.key_pressed(*key) && k < count {
                        quick = Some(k);
                    }
                }
            });
            if enter {
                if let Some(sel) = self.selected { quick = Some(sel); }
            }
            if let Some(i) = quick {
                self.launch_app(i);
                self.visible = false;
                self.selected = None;
            }
        }

        let angles: Vec<f32> = (0..count)
            .map(|i| {
                if count == 1 { 0.0 }
                else { -max_angle + 2.0 * max_angle * (i as f32) / ((count - 1) as f32) }
            })
            .collect();
        let mid = (count as f32 - 1.0) * 0.5;
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by_key(|&i| ((i as f32 - mid).abs() * 2.0) as usize);
        let mut delay = vec![0.0_f32; count];
        for (rank, &i) in order.iter().enumerate() {
            delay[i] = (rank as f32 * 0.05).min(0.24);
        }
        let mut positions = Vec::with_capacity(count);
        let mut locals = Vec::with_capacity(count);
        for i in 0..count {
            let e = ease_out_cubic(((p - delay[i]) / 0.38).clamp(0.0, 1.0));
            positions.push(center + egui::vec2(angles[i].sin(), -angles[i].cos()) * (radius * e));
            locals.push(e);
        }

        let mut hovered: Option<usize> = None;
        if self.visible && count > 0 {
            if let Some(hp) = egui_context.input(|i| i.pointer.hover_pos()) {
                let mut best_i = 0;
                let mut best_d = f32::MAX;
                for (i, pp) in positions.iter().enumerate() {
                    let d = hp.distance(*pp);
                    if d < best_d { best_d = d; best_i = i; }
                }
                hovered = Some(best_i);
            }
        }
        let effective = hovered.or(self.selected).filter(|&i| i < count);

        let mut click_pos: Option<egui::Pos2> = None;
        let mut right_clicked = false;

        egui::Area::new(egui::Id::new("snap_flower"))
            .fixed_pos(egui::Pos2::ZERO)
            .show(egui_context, |ui| {
                let (_r, response) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
                let painter = ui.painter();

                let panel_t = ease_out_cubic((p / 0.25).clamp(0.0, 1.0));
                painter.rect_filled(screen, 16.0 * s, with_alpha(COL_PANEL, (240.0 * panel_t) as u8));
                painter.rect_stroke(
                    screen.shrink(0.5),
                    16.0 * s,
                    egui::Stroke::new(1.0_f32, with_alpha(COL_STROKE, (110.0 * panel_t) as u8)),
                );

                if count >= 2 {
                    let guide_t = ease_out_cubic(((p - 0.10) / 0.50).clamp(0.0, 1.0));
                    if guide_t > 0.0 {
                        let pts: Vec<egui::Pos2> = (0..=64)
                            .map(|st| {
                                let a = angles[0] + (angles[count - 1] - angles[0]) * (st as f32 / 64.0);
                                center + egui::vec2(a.sin(), -a.cos()) * radius
                            })
                            .collect();
                        painter.add(egui::Shape::line(pts, egui::Stroke::new(1.0_f32, with_alpha(COL_ARC, (60.0 * guide_t) as u8))));
                    }
                }

                let needle_count = if count >= 2 { count - 1 } else { count };
                for j in 0..needle_count {
                    let nd = (j as f32 * 0.03).min(0.12);
                    let nl = ease_out_cubic(((p - 0.60 - nd) / 0.28).clamp(0.0, 1.0));
                    if nl <= 0.0 { continue; }
                    let (na, max_len) = if count >= 2 {
                        ((angles[j] + angles[j + 1]) * 0.5, radius * 0.92)
                    } else {
                        (angles[0], (radius - base_r - 12.0).max(40.0))
                    };
                    let tip = center + egui::vec2(na.sin(), -na.cos()) * (max_len * nl);
                    let a = (235.0 * nl) as u8;
                    draw_gradient_line(painter, center, tip, with_alpha(COL_CIRCLE_HOVER, (40.0 * nl) as u8), with_alpha(COL_STROKE, (26.0 * nl) as u8), 8.0 * s);
                    draw_gradient_line(painter, center, tip, with_alpha(COL_STROKE, a), with_alpha(COL_STROKE_HOVER, a), 2.2 * s);
                    painter.circle_filled(tip, 2.6 * s, with_alpha(COL_STROKE_HOVER, a));
                }

                for i in 0..count {
                    let e = locals[i];
                    if e <= 0.001 { continue; }
                    let pp = positions[i];
                    let is_active = effective == Some(i);
                    let ht = egui_context.animate_bool_with_time(
                        egui::Id::new("snap_hover").with(i),
                        is_active,
                        0.12 * (0.25 / speed),
                    );
                    let r = (base_r + 7.0 * s * ht) * e.max(0.05);
                    let alpha = (255.0 * e) as u8;
                    if ht > 0.01 {
                        painter.circle_filled(pp, r + 10.0 * s * ht, with_alpha(COL_CIRCLE_HOVER, (36.0 * ht * e) as u8));
                    }
                    painter.circle_filled(pp, r, with_alpha(lerp_color(COL_CIRCLE, COL_CIRCLE_HOVER, ht), alpha));
                    painter.circle_stroke(pp, r, egui::Stroke::new((2.0 + 1.2 * ht) * s, with_alpha(lerp_color(COL_STROKE, COL_STROKE_HOVER, ht), alpha)));
                    if self.selected == Some(i) && hovered != Some(i) {
                        painter.circle_stroke(pp, r + 5.0 * s, egui::Stroke::new(1.5_f32 * s, with_alpha(COL_HUB, (220.0 * e) as u8)));
                    }
                    let job = egui::text::LayoutJob::simple(
                        apps[i].name.clone(),
                        egui::FontId::proportional(15.0 * s),
                        with_alpha(egui::Color32::WHITE, alpha),
                        r * 1.6,
                    );
                    let galley = painter.layout_job(job);
                    painter.galley(pp - galley.size() * 0.5, galley, egui::Color32::WHITE);
                    if i < 9 {
                        painter.text(
                            pp + egui::vec2(0.0, r + 13.0 * s),
                            egui::Align2::CENTER_CENTER,
                            format!("{}", i + 1),
                            egui::FontId::proportional(12.0 * s),
                            with_alpha(if is_active { COL_HUB } else { COL_MUTED }, (170.0 * e) as u8),
                        );
                    }
                }

                if count == 0 {
                    painter.text(egui::pos2(w * 0.5, h * 0.42), egui::Align2::CENTER_CENTER,
                        "Список приложений пуст", egui::FontId::proportional(22.0 * s), with_alpha(egui::Color32::WHITE, (230.0 * p) as u8));
                    painter.text(egui::pos2(w * 0.5, h * 0.42 + 30.0 * s), egui::Align2::CENTER_CENTER,
                        "Добавьте программы: трей → «Открыть окно настроек»", egui::FontId::proportional(14.0 * s), with_alpha(COL_MUTED, (220.0 * p) as u8));
                } else {
                    painter.text(egui::pos2(w * 0.5, 24.0 * s), egui::Align2::CENTER_CENTER,
                        "ЛКМ — запуск ближайшего · 1–9 — быстрый запуск · ←/→ + Enter — выбор · Esc / ПКМ — скрыть",
                        egui::FontId::proportional(13.0 * s), with_alpha(COL_MUTED, (190.0 * panel_t) as u8));
                }

                if response.clicked() { click_pos = response.interact_pointer_pos(); }
                if response.secondary_clicked() { right_clicked = true; }
            });

        if let Some(pos) = click_pos {
            if self.visible && count > 0 {
                let mut best_i = 0;
                let mut best_d = f32::MAX;
                for (i, pp) in positions.iter().enumerate() {
                    let d = pos.distance(*pp);
                    if d < best_d { best_d = d; best_i = i; }
                }
                self.launch_app(best_i);
            }
            self.visible = false;
        }
        if right_clicked {
            self.visible = false;
        }
        egui_context.request_repaint();
    }

    fn draw_settings(
        &mut self,
        egui_context: &egui::Context,
        glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend,
    ) {
        let acc = self.accent_color();

        let (wx, wy, ww, wh) = glfw_backend
            .glfw
            .with_primary_monitor(|_, m| {
                m.map(|m| m.get_workarea()).unwrap_or((0, 0, 1920, 1080))
            });

        let ppp = egui_context.pixels_per_point();

        let desired = if self.settings_maximized {
            (ww, wh)
        } else {
            (
                (760.0 * ppp).round() as i32,
                (540.0 * ppp).round() as i32,
            )
        };
        if !self.settings_initialized || self.settings_size != desired {
            if !self.settings_initialized {
                let sx = wx + (ww - desired.0) / 2;
                let sy = wy + (wh - desired.1) / 2;
                glfw_backend.window.set_pos(sx, sy);
                self.settings_initialized = true;
                unsafe {
                    let hwnd = HWND(glfw_backend.window.get_win32_window() as *mut c_void);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
            glfw_backend.window.set_size(desired.0, desired.1);
            self.settings_size = desired;
            self.last_rect = None;
        }
        sync_screen(glfw_backend, egui_context);
        glfw_backend.set_passthrough(false);

        let corner = if self.settings_maximized { 0.0 } else { 10.0 };
        let mut close_requested = false;
        let mut icons_dirty = false;

        egui::TopBottomPanel::top("settings_titlebar")
            .exact_height(34.0)
            .frame(
                egui::Frame::none()
                    .fill(lerp_color(egui::Color32::from_rgb(20, 20, 28), acc, 0.16))
                    .rounding(egui::Rounding { nw: corner, ne: corner, sw: 0.0, se: 0.0 }),
            )
            .show(egui_context, |ui| {
                let full_rect = ui.max_rect();
                let btn_w = 42.0;
                let h = full_rect.height();
                let close_rect = egui::Rect::from_min_size(egui::pos2(full_rect.max.x - btn_w, full_rect.min.y), egui::vec2(btn_w, h));
                let max_rect = egui::Rect::from_min_size(egui::pos2(full_rect.max.x - btn_w * 2.0, full_rect.min.y), egui::vec2(btn_w, h));
                let min_rect = egui::Rect::from_min_size(egui::pos2(full_rect.max.x - btn_w * 3.0, full_rect.min.y), egui::vec2(btn_w, h));
                let drag_rect = egui::Rect::from_min_max(full_rect.min, egui::pos2(full_rect.max.x - btn_w * 3.0, full_rect.max.y));
                let drag_resp = ui.interact(drag_rect, ui.id().with("title_drag"), egui::Sense::click_and_drag());
                ui.painter().text(
                    egui::pos2(drag_rect.min.x + 10.0, drag_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "The Snap — Настройки",
                    egui::FontId::proportional(14.0),
                    egui::Color32::from_rgb(228, 228, 238),
                );
                if titlebar_button(ui, min_rect, ui.id().with("btn_min"), TitleButton::Minimize) {
                    unsafe {
                        let hwnd = HWND(glfw_backend.window.get_win32_window() as *mut c_void);
                        let _ = ShowWindow(hwnd, SW_MINIMIZE);
                    }
                }
                let max_kind = if self.settings_maximized { TitleButton::Restore } else { TitleButton::Maximize };
                if titlebar_button(ui, max_rect, ui.id().with("btn_max"), max_kind) {
                    self.toggle_maximize(glfw_backend);
                }
                if titlebar_button(ui, close_rect, ui.id().with("btn_close"), TitleButton::Close) {
                    close_requested = true;
                }
                if drag_resp.double_clicked() {
                    self.toggle_maximize(glfw_backend);
                }
                if drag_resp.drag_started() {
                    if self.settings_maximized {
                        self.toggle_maximize(glfw_backend);
                    }
                    unsafe {
                        let hwnd = HWND(glfw_backend.window.get_win32_window() as *mut c_void);
                        let _ = ReleaseCapture();
                        SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(2), LPARAM(0));
                    }
                }
            });

        egui::TopBottomPanel::bottom("settings_footer")
            .exact_height(30.0)
            .frame(
                egui::Frame::none()
                    .fill(lerp_color(egui::Color32::from_rgb(16, 16, 22), acc, 0.13))
                    .rounding(egui::Rounding { nw: 0.0, ne: 0.0, sw: corner, se: corner })
                    .inner_margin(egui::Margin::symmetric(12.0, 6.0)),
            )
            .show(egui_context, |ui| {
                ui.horizontal(|ui| {
                    let now = egui_context.input(|i| i.time);
                    if now - self.saved_at < 1.6 {
                        ui.label(egui::RichText::new("✓ Сохранено").color(egui::Color32::from_rgb(120, 220, 140)).size(12.0));
                    } else {
                        ui.label(egui::RichText::new("Данные хранятся скрыто: реестр HKCU\\Software\\the-snap").color(egui::Color32::from_rgb(150, 150, 175)).size(12.0));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new("Alt+X — панель запуска").color(egui::Color32::from_rgb(150, 150, 175)).size(12.0));
                    });
                });
            });

        egui::CentralPanel::default().show(egui_context, |ui| {
            ui.add_space(6.0);
            ui.heading(egui::RichText::new("Приложения быстрого запуска").size(18.0));
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("Имя отображается на панели, команда — путь к .exe или имя программы из PATH.")
                    .color(egui::Color32::from_rgb(160, 160, 185))
                    .size(12.5),
            );
            ui.add_space(10.0);

            let mut any_changed = false;

            if ui.checkbox(&mut self.autostart, "Запускать вместе с Windows").changed() {
                if !set_autostart(self.autostart) {
                    self.autostart = !self.autostart;
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Скорость анимации:");
                ui.spacing_mut().slider_width = 220.0;
                let s = egui::Slider::new(&mut self.config.anim_speed, 0.05..=1.0)
                    .custom_formatter(|v, _| format!("{}%", (v * 100.0).round() as i32));
                if ui.add(s).changed() { any_changed = true; }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Масштаб интерфейса:");
                ui.spacing_mut().slider_width = 220.0;
                let s = egui::Slider::new(&mut self.config.ui_scale, 0.75..=2.5)
                    .custom_formatter(|v, _| format!("{}%", (v * 100.0).round() as i32));
                if ui.add(s).on_hover_text("Текст рисуется 1:1 с экраном при любом значении").changed() {
                    any_changed = true;
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Цвет темы (HEX):");
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.color_input)
                        .desired_width(110.0)
                        .hint_text("#7064F0")
                        .font(egui::TextStyle::Monospace),
                );
                let parsed = parse_hex_color(&self.color_input);
                let (swatch, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                ui.painter().rect_filled(swatch, 5.0, parsed.unwrap_or(egui::Color32::from_rgb(50, 50, 60)));
                ui.painter().rect_stroke(swatch, 5.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 60)));
                if parsed.is_none() && !self.color_input.trim().is_empty() {
                    ui.label(egui::RichText::new("неверный HEX").color(egui::Color32::from_rgb(255, 110, 120)).size(12.0));
                }
                if resp.changed() {
                    if let Some(c) = parsed {
                        self.config.accent = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
                        any_changed = true;
                        icons_dirty = true;
                    }
                }
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            let mut to_remove: Option<usize> = None;
            let mut to_move: Option<(usize, usize)> = None;
            let mut to_launch: Option<usize> = None;

            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if self.config.apps.is_empty() {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new("Список пуст").size(16.0));
                        ui.label(egui::RichText::new("Добавьте первое приложение кнопкой ниже.").color(egui::Color32::from_rgb(160, 160, 185)));
                    });
                    ui.add_space(8.0);
                }
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Имя").strong());
                    ui.add_space(104.0);
                    ui.label(egui::RichText::new("Путь / команда").strong());
                });
                let apps_len = self.config.apps.len();
                for (i, app) in self.config.apps.iter_mut().enumerate() {
                    ui.add_space(2.0);
                    let reserve = 4.0 * 28.0 + 3.0 * 6.0 + 12.0;
                    let name_w = 140.0;
                    let path_w = (ui.available_width() - name_w - reserve).clamp(120.0, 4000.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::TextEdit::singleline(&mut app.name).desired_width(name_w).hint_text("Имя")).changed() {
                            any_changed = true;
                        }
                        if ui.add(egui::TextEdit::singleline(&mut app.command).desired_width(path_w).hint_text("C:\\...\\app.exe или app.exe")).changed() {
                            any_changed = true;
                        }
                        let can_launch = !app.command.trim().is_empty();
                        if ui.add_enabled(can_launch, egui::Button::new("»").min_size(egui::vec2(26.0, 24.0))).on_hover_text("Запустить для проверки").clicked() {
                            to_launch = Some(i);
                        }
                        if ui.add_enabled(i > 0, egui::Button::new("^").min_size(egui::vec2(26.0, 24.0))).on_hover_text("Выше").clicked() {
                            to_move = Some((i, i - 1));
                        }
                        if ui.add_enabled(i + 1 < apps_len, egui::Button::new("v").min_size(egui::vec2(26.0, 24.0))).on_hover_text("Ниже").clicked() {
                            to_move = Some((i, i + 1));
                        }
                        if ui.button(egui::RichText::new("−").color(egui::Color32::from_rgb(255, 120, 130))).on_hover_text("Удалить").clicked() {
                            to_remove = Some(i);
                        }
                    });
                }
                ui.add_space(10.0);
                if ui.add(
                    egui::Button::new("+  Добавить приложение")
                        .min_size(egui::vec2(185.0, 28.0))
                        .fill(darken(acc, 0.55)),
                ).clicked() {
                    self.config.apps.push(AppEntry::default());
                    any_changed = true;
                }
            });

            if let Some((a, b)) = to_move {
                self.config.apps.swap(a, b);
                any_changed = true;
            }
            if let Some(i) = to_remove {
                self.config.apps.remove(i);
                any_changed = true;
            }
            if let Some(i) = to_launch {
                self.launch_app(i);
            }
            if any_changed {
                self.save_config();
                self.saved_at = egui_context.input(|i| i.time);
            }
        });

        if icons_dirty {
            self.refresh_icons(glfw_backend);
        }

        let screen = egui_context.screen_rect();
        egui_context
            .layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("settings_border")))
            .rect_stroke(screen.shrink(0.5), corner, egui::Stroke::new(1.0_f32, darken(acc, 0.35)));

        if close_requested {
            self.exit_settings(glfw_backend);
        }
        egui_context.request_repaint();
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let name = wide("Local\\the-snap-single-instance");
        if let Ok(h) = CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
            // Хендл намеренно не закрываем: мьютекс живёт до выхода процесса.
            let _ = h;
        }
    }
    let app = SnapApp::new();
    start(app);
}
use std::ffi::c_void;
use std::process::Command;

use egui_overlay::{start, EguiOverlay};
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager,
};
use serde::{Deserialize, Serialize};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuId, MenuItem},
    TrayIcon, TrayIconBuilder,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, GWL_EXSTYLE, GWL_STYLE, HWND_NOTOPMOST, HWND_TOPMOST, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MINIMIZE, WM_NCLBUTTONDOWN,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

const WS_POPUP: u32 = 0x8000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;

#[derive(Deserialize, Serialize, Clone, Default)]
struct AppEntry {
    #[serde(default)]
    name: String,
    #[serde(default)]
    command: String,
}

#[derive(Deserialize, Serialize, Default)]
struct AppConfig {
    #[serde(default)]
    apps: Vec<AppEntry>,
}

#[derive(PartialEq, Clone, Copy)]
enum Mode {
    Flower,
    Settings,
}

#[derive(Clone, Copy)]
enum TitleButton {
    Minimize,
    Maximize,
    Restore,
    Close,
}

struct SnapApp {
    config: AppConfig,
    visible: bool,
    mode: Mode,
    settings_initialized: bool,
    settings_maximized: bool,
    settings_restore_rect: Option<(i32, i32, i32, i32)>,
    window_initialized: bool,
    _hotkey_manager: GlobalHotKeyManager,
    toggle_hotkey_id: u32,
    _tray: TrayIcon,
    tray_settings_id: MenuId,
    tray_quit_id: MenuId,
}

fn load_config() -> AppConfig {
    std::fs::read_to_string("config.toml")
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

fn make_icon() -> tray_icon::Icon {
    let size = 32u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let c = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - c + 0.5;
            let dy = y as f32 - c + 0.5;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist < size as f32 * 0.42 {
                rgba.extend_from_slice(&[130, 130, 230, 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    tray_icon::Icon::from_rgba(rgba, size, size).expect("icon")
}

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
        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Гарантирует borderless-стиль (WS_POPUP) — мы рисуем свою шапку с 3 кнопками.
fn set_borderless(hwnd_ptr: *mut c_void) {
    unsafe {
        let hwnd = HWND(hwnd_ptr);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let new_style = (style & !0x00CF_0000) | WS_POPUP | WS_VISIBLE;
        SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);
        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn set_window_topmost(hwnd_ptr: *mut c_void, topmost: bool) {
    unsafe {
        let hwnd = HWND(hwnd_ptr);
        let insert_after = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn titlebar_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    kind: TitleButton,
) -> bool {
    let response = ui.interact(rect, id, egui::Sense::click());
    let painter = ui.painter();

    if response.hovered() {
        let bg = if matches!(kind, TitleButton::Close) {
            egui::Color32::from_rgb(232, 17, 35)
        } else {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 32)
        };
        painter.rect_filled(rect, 0.0, bg);
    }

    let stroke = egui::Stroke::new(1.4, egui::Color32::from_rgb(230, 230, 240));
    let c = rect.center();
    match kind {
        TitleButton::Minimize => {
            painter.line_segment(
                [egui::pos2(c.x - 5.0, c.y), egui::pos2(c.x + 5.0, c.y)],
                stroke,
            );
        }
        TitleButton::Maximize => {
            painter.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0)),
                0.0,
                stroke,
            );
        }
        TitleButton::Restore => {
            let r1 = egui::Rect::from_min_size(
                egui::pos2(c.x - 5.0, c.y - 3.0),
                egui::vec2(8.0, 8.0),
            );
            let r2 = egui::Rect::from_min_size(
                egui::pos2(c.x - 3.0, c.y - 5.0),
                egui::vec2(8.0, 8.0),
            );
            painter.rect_stroke(r1, 0.0, stroke);
            painter.rect_stroke(r2, 0.0, stroke);
        }
        TitleButton::Close => {
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.0, c.y - 5.0),
                    egui::pos2(c.x + 5.0, c.y + 5.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.0, c.y + 5.0),
                    egui::pos2(c.x + 5.0, c.y - 5.0),
                ],
                stroke,
            );
        }
    }
    response.clicked()
}

fn quad_bezier(p0: egui::Pos2, p1: egui::Pos2, p2: egui::Pos2, t: f32) -> egui::Pos2 {
    let u = 1.0 - t;
    egui::pos2(
        u * u * p0.x + 2.0 * u * t * p1.x + t * t * p2.x,
        u * u * p0.y + 2.0 * u * t * p1.y + t * t * p2.y,
    )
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
    if len < 0.01 {
        return;
    }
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

impl SnapApp {
    fn new() -> Self {
        let config = load_config();

        let hotkey_manager =
            GlobalHotKeyManager::new().expect("Не удалось создать менеджер горячих клавиш");
        let toggle_hotkey = HotKey::new(Some(Modifiers::ALT), Code::KeyX);
        let toggle_hotkey_id = toggle_hotkey.id();
        hotkey_manager
            .register(toggle_hotkey)
            .expect("Не удалось зарегистрировать горячую клавишу");

        let menu = Menu::new();
        let settings_item = MenuItem::new("Открыть окно настроек", true, None);
        let quit_item = MenuItem::new("Выйти из the-snap", true, None);
        let tray_settings_id = settings_item.id().clone();
        let tray_quit_id = quit_item.id().clone();
        let _ = menu.append(&settings_item);
        let _ = menu.append(&quit_item);

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon(make_icon())
            .with_tooltip("The Snap")
            .build()
            .expect("Не удалось создать трей-иконку");

        Self {
            config,
            visible: false,
            mode: Mode::Flower,
            settings_initialized: false,
            settings_maximized: false,
            settings_restore_rect: None,
            window_initialized: false,
            _hotkey_manager: hotkey_manager,
            toggle_hotkey_id,
            _tray: tray,
            tray_settings_id,
            tray_quit_id,
        }
    }

    fn save_config(&self) {
        if let Ok(s) = toml::to_string(&self.config) {
            let _ = std::fs::write("config.toml", s);
        }
    }

    fn launch_app(&self, index: usize) {
        if let Some(app) = self.config.apps.get(index) {
            if let Err(e) = Command::new(&app.command).spawn() {
                eprintln!("Не удалось запустить {}: {}", app.name, e);
            }
        }
    }

    fn toggle_maximize(
        &mut self,
        glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend,
    ) {
        let (wx, wy, ww, wh) = glfw_backend
            .glfw
            .with_primary_monitor(|_, m| {
                m.map(|m| m.get_workarea()).unwrap_or((0, 0, 1920, 1080))
            });

        if !self.settings_maximized {
            let pos = glfw_backend.window.get_pos();
            let size = glfw_backend.window.get_size();
            self.settings_restore_rect = Some((pos.0, pos.1, size.0, size.1));
            glfw_backend.window.set_pos(wx, wy);
            glfw_backend.window.set_size(ww, wh);
            self.settings_maximized = true;
        } else {
            if let Some((rx, ry, rw, rh)) = self.settings_restore_rect.take() {
                glfw_backend.window.set_pos(rx, ry);
                glfw_backend.window.set_size(rw, rh);
            }
            self.settings_maximized = false;
        }
    }

    fn enter_settings(&mut self, glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend) {
        if self.mode == Mode::Settings {
            unsafe {
                let hwnd = HWND(glfw_backend.window.get_win32_window() as *mut c_void);
                let _ = SetForegroundWindow(hwnd);
            }
            return;
        }
        self.mode = Mode::Settings;
        self.visible = false;
        self.settings_initialized = false;
        self.settings_maximized = false;
        self.settings_restore_rect = None;

        let ptr = glfw_backend.window.get_win32_window() as *mut c_void;
        set_borderless(ptr);
        set_window_topmost(ptr, false);
        set_taskbar_visible(ptr, true);
    }

    fn exit_settings(&mut self, glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend) {
        self.mode = Mode::Flower;
        self.visible = false;
        self.settings_initialized = false;
        self.settings_maximized = false;
        self.settings_restore_rect = None;

        let ptr = glfw_backend.window.get_win32_window() as *mut c_void;
        set_borderless(ptr);
        set_window_topmost(ptr, true);
        set_taskbar_visible(ptr, false);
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
            self.window_initialized = true;
        }

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.tray_quit_id {
                std::process::exit(0);
            } else if event.id == self.tray_settings_id {
                self.enter_settings(glfw_backend);
            }
        }

        if let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id() == self.toggle_hotkey_id && self.mode == Mode::Flower {
                self.visible = true;
            }
        }

        if egui_context.input(|i| i.key_pressed(egui::Key::Escape)) {
            match self.mode {
                Mode::Settings => self.exit_settings(glfw_backend),
                Mode::Flower => {
                    if self.visible {
                        self.visible = false;
                    }
                }
            }
        }

        match self.mode {
            Mode::Settings => {
                let _ = egui_context.animate_bool_with_time(
                    egui::Id::new("snap_anim"),
                    false,
                    0.28,
                );
                self.draw_settings(egui_context, glfw_backend);
            }
            Mode::Flower => self.draw_flower(egui_context, glfw_backend),
        }
    }
}

impl SnapApp {
    fn draw_settings(
        &mut self,
        egui_context: &egui::Context,
        glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend,
    ) {
        if !self.settings_initialized {
            let (wx, wy, ww, wh) = glfw_backend
                .glfw
                .with_primary_monitor(|_, m| {
                    m.map(|m| m.get_workarea()).unwrap_or((0, 0, 1920, 1080))
                });
            let sw = 720;
            let sh = 520;
            let sx = wx + (ww - sw) / 2;
            let sy = wy + (wh - sh) / 2;
            glfw_backend.window.set_pos(sx, sy);
            glfw_backend.window.set_size(sw, sh);
            self.settings_initialized = true;
            unsafe {
                let hwnd = HWND(glfw_backend.window.get_win32_window() as *mut c_void);
                let _ = SetForegroundWindow(hwnd);
            }
        }

        glfw_backend.set_passthrough(false);

        let mut close_requested = false;

        // --- Собственная шапка окна с 3 кнопками ---
        egui::TopBottomPanel::top("settings_titlebar")
            .exact_height(34.0)
            .frame(egui::Frame::none().fill(egui::Color32::from_rgb(28, 28, 34)))
            .show(egui_context, |ui| {
                let full_rect = ui.max_rect();
                let btn_w = 42.0;
                let h = full_rect.height();

                let close_rect = egui::Rect::from_min_size(
                    egui::pos2(full_rect.max.x - btn_w, full_rect.min.y),
                    egui::vec2(btn_w, h),
                );
                let max_rect = egui::Rect::from_min_size(
                    egui::pos2(full_rect.max.x - btn_w * 2.0, full_rect.min.y),
                    egui::vec2(btn_w, h),
                );
                let min_rect = egui::Rect::from_min_size(
                    egui::pos2(full_rect.max.x - btn_w * 3.0, full_rect.min.y),
                    egui::vec2(btn_w, h),
                );

                let drag_rect = egui::Rect::from_min_max(
                    full_rect.min,
                    egui::pos2(full_rect.max.x - btn_w * 3.0, full_rect.max.y),
                );

                let drag_resp = ui.interact(
                    drag_rect,
                    ui.id().with("title_drag"),
                    egui::Sense::click_and_drag(),
                );

                ui.painter().text(
                    egui::pos2(drag_rect.min.x + 10.0, drag_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "The Snap — Настройки",
                    egui::FontId::proportional(14.0),
                    egui::Color32::from_rgb(225, 225, 235),
                );

                if titlebar_button(ui, min_rect, ui.id().with("btn_min"), TitleButton::Minimize) {
                    unsafe {
                        let hwnd = HWND(glfw_backend.window.get_win32_window() as *mut c_void);
                        let _ = ShowWindow(hwnd, SW_MINIMIZE);
                    }
                }

                let max_kind = if self.settings_maximized {
                    TitleButton::Restore
                } else {
                    TitleButton::Maximize
                };
                if titlebar_button(ui, max_rect, ui.id().with("btn_max"), max_kind) {
                    self.toggle_maximize(glfw_backend);
                }

                if titlebar_button(ui, close_rect, ui.id().with("btn_close"), TitleButton::Close) {
                    close_requested = true;
                }

                // Двойной клик по шапке — развернуть/восстановить
                if drag_resp.double_clicked() {
                    self.toggle_maximize(glfw_backend);
                }

                // Перетаскивание окна через нативный Win32 caption-move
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

        // --- Основная область ---
        egui::CentralPanel::default().show(egui_context, |ui| {
            ui.add_space(4.0);
            ui.label("Список приложений (имя и путь/команда):");
            ui.add_space(6.0);

            let mut to_remove: Option<usize> = None;
            let mut any_changed = false;

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Grid::new("apps_grid")
                        .num_columns(3)
                        .striped(true)
                        .spacing([10.0, 6.0])
                        .min_col_width(220.0)
                        .show(ui, |ui| {
                            ui.strong("Имя");
                            ui.strong("Путь / команда");
                            ui.strong("");
                            ui.end_row();

                            for (i, app) in self.config.apps.iter_mut().enumerate() {
                                if ui.text_edit_singleline(&mut app.name).changed() {
                                    any_changed = true;
                                }
                                if ui.text_edit_singleline(&mut app.command).changed() {
                                    any_changed = true;
                                }
                                if ui.button("−").on_hover_text("Удалить").clicked() {
                                    to_remove = Some(i);
                                }
                                ui.end_row();
                            }
                        });

                    if let Some(i) = to_remove {
                        self.config.apps.remove(i);
                        any_changed = true;
                    }

                    ui.add_space(10.0);

                    // Компактная кнопка добавления (не на всю ширину)
                    ui.horizontal(|ui| {
                        let add_btn = egui::Button::new("+  Добавить приложение")
                            .min_size(egui::vec2(185.0, 28.0))
                            .fill(egui::Color32::from_rgb(45, 55, 85));
                        if ui.add(add_btn).clicked() {
                            self.config.apps.push(AppEntry::default());
                            any_changed = true;
                        }
                    });
                });

            if any_changed {
                self.save_config();
            }
        });

        // Тонкая рамка по периметру окна настроек
        let screen = egui_context.screen_rect();
        egui_context
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("settings_border"),
            ))
            .rect_stroke(
                screen,
                0.0,
                egui::Stroke::new(1.0, egui::Color32::from_rgb(65, 65, 82)),
            );

        if close_requested {
            self.exit_settings(glfw_backend);
        }

        egui_context.request_repaint();
    }

    fn draw_flower(
        &mut self,
        egui_context: &egui::Context,
        glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend,
    ) {
        let anim_t =
            egui_context.animate_bool_with_time(egui::Id::new("snap_anim"), self.visible, 0.28);

        if !self.visible && anim_t <= 0.001 {
            glfw_backend.set_passthrough(true);
            egui_context.request_repaint();
            return;
        }

        let (wx, wy, ww, wh) = glfw_backend
            .glfw
            .with_primary_monitor(|_, m| {
                m.map(|m| m.get_workarea()).unwrap_or((0, 0, 1920, 1080))
            });
        glfw_backend.window.set_pos(wx, wy);
        glfw_backend.window.set_size(ww, wh);

        let screen = egui_context.screen_rect();
        let w = screen.width();
        let h = screen.height();
        let center = egui::pos2(w / 2.0, h);

        let apps = &self.config.apps;
        let count = apps.len();

        let radius = h * 0.55;
        let max_angle = 75.0_f32.to_radians();
        let mut finals: Vec<egui::Pos2> = Vec::with_capacity(count);
        for i in 0..count {
            let angle = if count == 1 {
                0.0
            } else {
                -max_angle + 2.0 * max_angle * (i as f32) / ((count - 1) as f32)
            };
            finals.push(egui::pos2(
                center.x + radius * angle.sin(),
                center.y - radius * angle.cos(),
            ));
        }

        let progress_base = if self.visible { anim_t } else { 1.0 - anim_t };
        let n = count as f32;
        let stagger = if count > 1 { 0.08 } else { 0.0 };
        let src_show = egui::pos2(w * 0.10, h + 60.0);
        let src_hide = egui::pos2(w * 0.90, h + 60.0);
        let ctrl_y = h * 0.35;

        let mut positions: Vec<egui::Pos2> = Vec::with_capacity(count);
        for i in 0..count {
            let local_raw = if count == 1 {
                progress_base
            } else {
                (progress_base * (1.0 + stagger * (n - 1.0)) - stagger * i as f32).clamp(0.0, 1.0)
            };
            let local = ease_out_cubic(local_raw);
            let final_pos = finals[i];

            let pos = if self.visible {
                let ctrl = egui::pos2((src_show.x + final_pos.x) * 0.5, ctrl_y);
                quad_bezier(src_show, ctrl, final_pos, local)
            } else {
                let ctrl = egui::pos2((final_pos.x + src_hide.x) * 0.5, ctrl_y);
                quad_bezier(final_pos, ctrl, src_hide, local)
            };
            positions.push(pos);
        }

        let hover_pos = egui_context.input(|i| i.pointer.hover_pos());
        let hovered_index: Option<usize> = if self.visible {
            hover_pos.and_then(|p| {
                positions
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        p.distance(**a)
                            .partial_cmp(&p.distance(**b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, _)| i)
            })
        } else {
            None
        };

        let mut click_pos: Option<egui::Pos2> = None;
        let mut right_clicked = false;

        egui::Area::new(egui::Id::new("snap_flower"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(egui_context, |ui| {
                let (_rect, response) =
                    ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
                let painter = ui.painter();

                for (i, pp) in positions.iter().enumerate() {
                    let is_hovered = Some(i) == hovered_index;
                    let c_center = if is_hovered {
                        egui::Color32::from_rgba_unmultiplied(205, 205, 255, 235)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(165, 165, 255, 191)
                    };
                    let c_petal = if is_hovered {
                        egui::Color32::from_rgba_unmultiplied(190, 190, 255, 200)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(140, 140, 220, 90)
                    };
                    let width = if is_hovered { 4.0 } else { 2.5 };
                    draw_gradient_line(painter, center, *pp, c_center, c_petal, width);
                }

                let center_alpha = if self.visible {
                    255
                } else {
                    (255.0 * progress_base) as u8
                };
                painter.circle_filled(
                    center,
                    8.0,
                    egui::Color32::from_rgba_unmultiplied(150, 150, 230, center_alpha),
                );

                for (i, app) in apps.iter().enumerate() {
                    let pp = positions[i];
                    let is_hovered = Some(i) == hovered_index;
                    let (fill, stroke, r) = if is_hovered {
                        (
                            egui::Color32::from_rgb(110, 110, 230),
                            egui::Color32::from_rgb(210, 210, 255),
                            60.0,
                        )
                    } else {
                        (
                            egui::Color32::from_rgb(60, 60, 130),
                            egui::Color32::from_rgb(100, 100, 180),
                            54.0,
                        )
                    };
                    painter.circle_filled(pp, r, fill);
                    painter.circle_stroke(pp, r, egui::Stroke::new(2.0, stroke));
                    painter.text(
                        pp,
                        egui::Align2::CENTER_CENTER,
                        &app.name,
                        egui::FontId::proportional(16.0),
                        egui::Color32::WHITE,
                    );
                }

                if response.clicked() {
                    click_pos = response.interact_pointer_pos();
                }
                if response.secondary_clicked() {
                    right_clicked = true;
                }
            });

        if let Some(pos) = click_pos {
            if self.visible && !positions.is_empty() {
                let mut best_i = 0;
                let mut best_d = f32::MAX;
                for (i, pp) in positions.iter().enumerate() {
                    let d = pos.distance(*pp);
                    if d < best_d {
                        best_d = d;
                        best_i = i;
                    }
                }
                self.launch_app(best_i);
            }
            self.visible = false;
        }
        if right_clicked {
            self.visible = false;
        }

        glfw_backend.set_passthrough(false);
        egui_context.request_repaint();
    }
}

fn main() {
    let app = SnapApp::new();
    start(app);
}
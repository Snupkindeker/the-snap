use std::process::Command;

use egui_overlay::{start, EguiOverlay};
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager,
};
use serde::Deserialize;

#[derive(Deserialize, Clone)]
struct AppEntry {
    name: String,
    command: String,
}

#[derive(Deserialize, Default)]
struct AppConfig {
    #[serde(default)]
    apps: Vec<AppEntry>,
}

struct SnapApp {
    config: AppConfig,
    visible: bool,
    _hotkey_manager: GlobalHotKeyManager,
    toggle_hotkey_id: u32,
}

impl SnapApp {
    fn new() -> Self {
        let config: AppConfig = std::fs::read_to_string("config.toml")
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default();

        let hotkey_manager =
            GlobalHotKeyManager::new().expect("Не удалось создать менеджер горячих клавиш");
        let toggle_hotkey = HotKey::new(Some(Modifiers::ALT), Code::KeyX);
        let toggle_hotkey_id = toggle_hotkey.id();

        hotkey_manager
            .register(toggle_hotkey)
            .expect("Не удалось зарегистрировать горячую клавишу");

        Self {
            config,
            visible: false,
            _hotkey_manager: hotkey_manager,
            toggle_hotkey_id,
        }
    }

    fn launch_app(&self, index: usize) {
        if let Some(app) = self.config.apps.get(index) {
            if let Err(e) = Command::new(&app.command).spawn() {
                eprintln!("Не удалось запустить {}: {}", app.name, e);
            }
        }
    }
}

impl EguiOverlay for SnapApp {
    fn gui_run(
        &mut self,
        egui_context: &egui::Context,
        _default_gfx_backend: &mut egui_render_three_d::ThreeDBackend,
        glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend,
    ) {
        // 1. Горячая клавиша: показываем оверлей
        if let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id() == self.toggle_hotkey_id {
                self.visible = true;
            }
        }

        // Esc — скрыть
        if self.visible && egui_context.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.visible = false;
        }

        if !self.visible {
            glfw_backend.set_passthrough(true);
            egui_context.request_repaint();
            return;
        }

        // 2. Растягиваем окно на весь workarea (логические координаты, без панели задач)
        let (wx, wy, ww, wh) = glfw_backend.glfw.with_primary_monitor(|_, m| {
            m.map(|m| m.get_workarea()).unwrap_or((0, 0, 1920, 1080))
        });
        glfw_backend.window.set_pos(wx, wy);
        glfw_backend.window.set_size(ww, wh);

        // 3. Координаты в egui
        let screen = egui_context.screen_rect();
        let w = screen.width();
        let h = screen.height();

        let center = egui::pos2(w / 2.0, h);

        let apps = &self.config.apps;
        let count = apps.len();

        // Геометрия цветка: радиус и максимальный угол разлёта
        let radius = h * 0.55;
        let max_angle = 75.0_f32.to_radians();

        let mut petal_positions: Vec<egui::Pos2> = Vec::with_capacity(count);
        for i in 0..count {
            let angle = if count == 1 {
                0.0
            } else {
                -max_angle + 2.0 * max_angle * (i as f32) / ((count - 1) as f32)
            };
            let px = center.x + radius * angle.sin();
            let py = center.y - radius * angle.cos();
            petal_positions.push(egui::pos2(px, py));
        }

        // 4. Ближайший к курсору лепесток (для подсветки)
        let hover_pos = egui_context.input(|i| i.pointer.hover_pos());
        let hovered_index: Option<usize> = hover_pos.and_then(|p| {
            petal_positions
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    p.distance(**a)
                        .partial_cmp(&p.distance(**b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i)
        });

        // 5. Рисуем всё в полноэкранной Area
        let mut click_pos: Option<egui::Pos2> = None;
        let mut right_clicked = false;

        egui::Area::new(egui::Id::new("snap_flower"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(egui_context, |ui| {
                let (_rect, response) =
                    ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());

                let painter = ui.painter();

                // Линии от центра к каждому лепестку
                for (i, pp) in petal_positions.iter().enumerate() {
                    let is_hovered = Some(i) == hovered_index;
                    let color = if is_hovered {
                        egui::Color32::from_rgba_unmultiplied(190, 190, 255, 220)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(150, 150, 220, 130)
                    };
                    let width = if is_hovered { 4.0 } else { 2.5 };
                    painter.line_segment([center, *pp], egui::Stroke::new(width, color));
                }

                // Лепестки
                for (i, app) in apps.iter().enumerate() {
                    let pp = petal_positions[i];
                    let is_hovered = Some(i) == hovered_index;

                    let (fill, stroke_color, r) = if is_hovered {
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
                    painter.circle_stroke(pp, r, egui::Stroke::new(2.0, stroke_color));

                    painter.text(
                        pp,
                        egui::Align2::CENTER_CENTER,
                        &app.name,
                        egui::FontId::proportional(16.0),
                        egui::Color32::WHITE,
                    );
                }

                // Маленькая точка в центре цветка
                painter.circle_filled(center, 8.0, egui::Color32::from_rgb(100, 100, 180));

                if response.clicked() {
                    click_pos = response.interact_pointer_pos();
                }
                if response.secondary_clicked() {
                    right_clicked = true;
                }
            });

        // 6. Обработка клика: ближайший лепесток
        if let Some(pos) = click_pos {
            if !petal_positions.is_empty() {
                let mut best_i = 0;
                let mut best_d = f32::MAX;
                for (i, pp) in petal_positions.iter().enumerate() {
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
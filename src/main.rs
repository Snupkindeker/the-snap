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
        // 1. Горячая клавиша: всегда показываем оверлей
        if let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id() == self.toggle_hotkey_id {
                self.visible = true;
            }
        }

        // Скрытие по Esc
        if self.visible && egui_context.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.visible = false;
        }

        if !self.visible {
            glfw_backend.set_passthrough(true);
            egui_context.request_repaint();
            return;
        }

        // 2. Определяем размер монитора автоматически
        let (monitor_width, monitor_height) =
            glfw_backend
                .glfw
                .with_primary_monitor(|_, monitor| {
                    monitor
                        .and_then(|m| m.get_video_mode())
                        .map(|mode| (mode.width as i32, mode.height as i32))
                        .unwrap_or((1920, 1080))
                });

        // 3. Окно оверлея прижимаем к низу по центру
        let overlay_width = 800;
        let overlay_height = 400;
        let x = (monitor_width - overlay_width) / 2;
        let y = monitor_height - overlay_height;
        glfw_backend.window.set_pos(x, y);
        glfw_backend.window.set_size(overlay_width, overlay_height);

        // 4. Рисуем лепестки
        let apps = &self.config.apps;
        let count = apps.len();
        let mut any_petal_clicked = false;

        if count > 0 {
            let radius = 160.0;
            // 120° — лепестки расходятся вверх веером, не уходя за нижнюю границу
            let total_angle = std::f32::consts::PI * 2.0 / 3.0;
            let angle_step = if count > 1 {
                total_angle / (count - 1) as f32
            } else {
                0.0
            };

            for (i, app) in apps.iter().enumerate() {
                let angle = if count == 1 {
                    0.0
                } else {
                    -total_angle / 2.0 + i as f32 * angle_step
                };
                let offset_x = radius * angle.sin();
                let offset_y = -radius * angle.cos();

                let response = egui::Area::new(egui::Id::new(("petal", i)))
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(offset_x, offset_y))
                    .show(egui_context, |ui| {
                        let petal_size = egui::vec2(100.0, 100.0);
                        let (rect, response) =
                            ui.allocate_exact_size(petal_size, egui::Sense::click());

                        let bg = if response.hovered() {
                            egui::Color32::from_rgb(120, 120, 220)
                        } else {
                            egui::Color32::from_rgb(70, 70, 140)
                        };

                        let painter = ui.painter();
                        painter.circle_filled(rect.center(), 48.0, bg);

                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            &app.name,
                            egui::FontId::proportional(15.0),
                            egui::Color32::WHITE,
                        );

                        response
                    });

                if response.inner.clicked() {
                    self.launch_app(i);
                    any_petal_clicked = true;
                }
            }
        }

        // 5. Клик по лепестку или пустому месту окна — скрываем оверлей
        if any_petal_clicked || egui_context.input(|i| i.pointer.any_click()) {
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
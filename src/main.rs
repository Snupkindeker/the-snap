use std::process::Command;

use egui_overlay::{start, EguiOverlay};
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager,
};
use serde::Deserialize;

/// Описание одного "лепестка" — приложения или скрипта.
#[derive(Deserialize, Clone)]
struct AppEntry {
    name: String,
    command: String,
}

/// Конфигурация, читаемая из config.toml.
#[derive(Deserialize, Default)]
struct AppConfig {
    #[serde(default)]
    apps: Vec<AppEntry>,
}

/// Состояние нашего приложения-оверлея.
struct SnapApp {
    config: AppConfig,
    visible: bool,
    _hotkey_manager: GlobalHotKeyManager,
    toggle_hotkey_id: u32,
}

impl SnapApp {
    fn new() -> Self {
        // Загружаем конфиг. Если файла нет — используем пустой список.
        let config: AppConfig = std::fs::read_to_string("config.toml")
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default();

        // Создаём менеджер глобальных горячих клавиш.
        let hotkey_manager = GlobalHotKeyManager::new().expect("Не удалось создать менеджер горячих клавиш");

        // Регистрируем Alt + M (правый Alt в global-hotkey не различается,
        // поэтому сработает любой Alt + M).
        let toggle_hotkey = HotKey::new(Some(Modifiers::ALT), Code::KeyM);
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

    /// Запускает приложение из конфига по индексу.
    fn launch_app(&self, index: usize) {
        if let Some(app) = self.config.apps.get(index) {
            // На Windows .exe можно запускать напрямую.
            // Для скриптов (.bat, .sh) логику нужно будет расширить.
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
        // Проверяем, не нажата ли наша горячая клавиша.
        if let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id() == self.toggle_hotkey_id {
                self.visible = !self.visible;
            }
        }

        // Если оверлей скрыт — не рисуем ничего и пропускаем ввод мыши.
        if !self.visible {
            glfw_backend.set_passthrough(true);
            egui_context.request_repaint();
            return;
        }

        // Оверлей видим: рисуем панель с кнопками.
        // Пока это не "цветок", а простая панель внизу экрана.
        egui::Area::new(egui::Id::new("snap_panel"))
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -40.0))
            .show(egui_context, |ui| {
                egui::Frame::window(ui.style())
                    .fill(egui::Color32::from_rgba_premultiplied(20, 20, 30, 220))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, app) in self.config.apps.iter().enumerate() {
                                let button = egui::Button::new(&app.name)
                                    .fill(egui::Color32::from_rgb(60, 60, 90));
                                if ui.add(button).clicked() {
                                    self.launch_app(i);
                                    self.visible = false; // скрываем оверлей после запуска
                                }
                            }
                        });
                    });
            });

        // Пока оверлей видим, ввод мыши не пропускаем.
        glfw_backend.set_passthrough(false);
        egui_context.request_repaint();
    }
}

fn main() {
    let app = SnapApp::new();
    start(app);
}
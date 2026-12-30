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

/// Квадратичная кривая Безье.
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

/// Рисует отрезок с градиентом из двух цветов (через Mesh — 2 треугольника).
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
    // Перпендикуляр к направлению линии, половинной толщины
    let n = egui::vec2(-dir.y, dir.x) / len * (width * 0.5);

    let a = from + n;
    let b = from - n;
    let c = to + n;
    let d = to - n;

    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(a, c_from);
    mesh.colored_vertex(b, c_from);
    mesh.colored_vertex(c, c_to);
    mesh.colored_vertex(d, c_to);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);

    painter.add(egui::Shape::mesh(mesh));
}

impl EguiOverlay for SnapApp {
    fn gui_run(
        &mut self,
        egui_context: &egui::Context,
        _default_gfx_backend: &mut egui_render_three_d::ThreeDBackend,
        glfw_backend: &mut egui_window_glfw_passthrough::GlfwBackend,
    ) {
        // --- горячая клавиша ---
        if let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id() == self.toggle_hotkey_id {
                self.visible = true;
            }
        }
        if self.visible && egui_context.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.visible = false;
        }

        // --- прогресс анимации 0..1 ---
        let anim_t = egui_context.animate_bool_with_time(
            egui::Id::new("snap_anim"),
            self.visible,
            0.28, // длительность вылета/ухода, сек
        );

        // Полностью скрыт и анимация закончилась — не рисуем, пропускаем ввод
        if !self.visible && anim_t <= 0.001 {
            glfw_backend.set_passthrough(true);
            egui_context.request_repaint();
            return;
        }

        // --- окно на весь workarea ---
        let (wx, wy, ww, wh) = glfw_backend.glfw.with_primary_monitor(|_, m| {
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

        // --- финальные позиции лепестков (веер из нижнего центра) ---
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

        // --- текущие (анимированные) позиции ---
        // При показе progress_base = anim_t (0→1), при скрытии = 1 - anim_t (0→1)
        let progress_base = if self.visible { anim_t } else { 1.0 - anim_t };
        let n = count as f32;
        let stagger = if count > 1 { 0.08 } else { 0.0 };

        // Источники: слева-снизу при появлении, справа-снизу при исчезновении
        let src_show = egui::pos2(w * 0.10, h + 60.0);
        let src_hide = egui::pos2(w * 0.90, h + 60.0);
        let ctrl_y = h * 0.35; // контрольная точка «поднятия»

        let mut positions: Vec<egui::Pos2> = Vec::with_capacity(count);
        for i in 0..count {
            let local_raw = if count == 1 {
                progress_base
            } else {
                (progress_base * (1.0 + stagger * (n - 1.0)) - stagger * i as f32)
                    .clamp(0.0, 1.0)
            };
            let local = ease_out_cubic(local_raw);
            let final_pos = finals[i];

            let pos = if self.visible {
                // вылетаем из левого низа к финалу
                let ctrl = egui::pos2((src_show.x + final_pos.x) * 0.5, ctrl_y);
                quad_bezier(src_show, ctrl, final_pos, local)
            } else {
                // уходим из финала в правый низ
                let ctrl = egui::pos2((final_pos.x + src_hide.x) * 0.5, ctrl_y);
                quad_bezier(final_pos, ctrl, src_hide, local)
            };
            positions.push(pos);
        }

        // --- ближайший к курсору лепесток (только когда цветок видим) ---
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

                // --- градиентные линии ---
                for (i, pp) in positions.iter().enumerate() {
                    let is_hovered = Some(i) == hovered_index;

                    // центр: ~75% непрозрачности; у лепестка — сильнее растворяется
                    let c_center = if is_hovered {
                        egui::Color32::from_rgba_unmultiplied(205, 205, 255, 235)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(165, 165, 255, 191) // 191/255 ≈ 75%
                    };
                    let c_petal = if is_hovered {
                        egui::Color32::from_rgba_unmultiplied(190, 190, 255, 200)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(140, 140, 220, 90)
                    };

                    let width = if is_hovered { 4.0 } else { 2.5 };
                    draw_gradient_line(painter, center, *pp, c_center, c_petal, width);
                }

                // --- точка в центре ---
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

                // --- лепестки ---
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

        // --- клик: запускаем ближайший лепесток, скрываем ---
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
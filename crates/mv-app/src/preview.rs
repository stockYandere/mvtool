//! Centre: the rendered frame, direct editing of cells, and transport controls.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use mv_core::{Template, srt::format_time};
use mv_render::{Quality, Renderer};

use crate::app::{Focus, MvApp};
use crate::bin::DragMedia;
use crate::theme;

#[derive(Default)]
pub struct PreviewState {
    renderer: Renderer,
    texture: Option<egui::TextureHandle>,
    key: Option<(u64, u64, [u32; 2])>,
    pan: Option<PanDrag>,
    overlay_drag: Option<(u32, Pos2, f32, f32)>,
}

struct PanDrag {
    scene: usize,
    cell: usize,
    start: Pos2,
    pan: (f32, f32),
    overflow: (f32, f32),
}

const TRANSPORT_H: f32 = 40.0;

pub fn show(app: &mut MvApp, ui: &mut egui::Ui) {
    let full = ui.available_rect_before_wrap();
    let area = Rect::from_min_max(full.min, Pos2::new(full.max.x, full.max.y - TRANSPORT_H));
    let (pw, ph) = (app.project.settings.width as f32, app.project.settings.height as f32);
    let scale = (area.width() / pw).min(area.height() / ph);
    let frame = Rect::from_center_size(area.center(), Vec2::new(pw * scale, ph * scale));

    // Re-render only when time, project, loaded pictures or size changed.
    let ppp = ui.ctx().pixels_per_point();
    // Smaller while playing so playback stays smooth; full detail when paused.
    let cap: f32 = if app.playback.is_playing() { 960.0 } else { 1600.0 };
    let max_w = cap.min(frame.width() * ppp).max(16.0);
    let size = [max_w as u32, ((max_w * ph / pw) as u32).max(16)];
    let key = (app.playhead, app.revision, size);
    if app.preview.key != Some(key) {
        let pix = app.preview.renderer.frame(&app.project, app.assets.images.as_ref(), app.playhead, size[0], size[1], Quality::Fast);
        let img = egui::ColorImage::from_rgba_premultiplied([size[0] as usize, size[1] as usize], pix.data());
        match &mut app.preview.texture {
            Some(t) => t.set(img, egui::TextureOptions::LINEAR),
            None => app.preview.texture = Some(ui.ctx().load_texture("preview", img, egui::TextureOptions::LINEAR)),
        }
        app.preview.key = Some(key);
    }

    let resp = ui.allocate_rect(full, Sense::click_and_drag());
    let painter = ui.painter_at(full);
    painter.rect_filled(full, 0.0, Color32::from_rgb(16, 17, 20));
    if let Some(t) = &app.preview.texture {
        painter.image(t.id(), frame, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }

    if app.project.scenes.is_empty() {
        painter.text(
            frame.center() - Vec2::new(0.0, 14.0),
            egui::Align2::CENTER_CENTER,
            "사진 · 음악 · 가사 파일을 끌어다 놓으세요",
            egui::FontId::proportional(22.0),
            Color32::WHITE,
        );
        painter.text(
            frame.center() + Vec2::new(0.0, 18.0),
            egui::Align2::CENTER_CENTER,
            "사진은 파일명 순서대로 한 장씩 장면이 됩니다",
            egui::FontId::proportional(14.0),
            theme::MUTED,
        );
    }

    // Cells of the scene under the playhead.
    let current = app.project.scene_at(app.playhead).map(|(i, _)| i);
    let cells: Vec<Rect> = current
        .map(|i| {
            let s = &app.project.scenes[i];
            Renderer::cell_rects(&app.project, s, pw, ph)
                .into_iter()
                .map(|r| Rect::from_min_size(frame.min + Vec2::new(r.x, r.y) * scale, Vec2::new(r.w, r.h) * scale))
                .collect()
        })
        .unwrap_or_default();
    let hit = |pos: Pos2| cells.iter().position(|r| r.contains(pos));
    let editing = current.is_some() && current == app.primary() && app.focus == Focus::Scenes;

    let pointer = resp.hover_pos();
    if let Some(i) = current {
        let show_cells =
            editing || app.project.scenes[i].template != Template::Single || egui::DragAndDrop::has_payload_of_type::<DragMedia>(ui.ctx());
        for (ci, r) in cells.iter().enumerate() {
            let selected = editing && ci == app.cell;
            let hovered = pointer.is_some_and(|p| r.contains(p));
            if selected {
                painter.rect_stroke(*r, 0.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
            } else if show_cells && hovered {
                painter.rect_stroke(*r, 0.0, Stroke::new(1.5, Color32::from_white_alpha(140)), StrokeKind::Inside);
            }
            if app.project.scenes[i].cells.get(ci).and_then(|c| c.media).is_none() {
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "+ 사진을 끌어다 놓기",
                    egui::FontId::proportional(13.0),
                    theme::MUTED,
                );
            }
        }
    }

    // Drop pictures onto a cell (or onto an empty project).
    if let Some(payload) = resp.dnd_release_payload::<DragMedia>() {
        match (current, pointer.and_then(hit)) {
            (Some(i), Some(ci)) => {
                let ids = &payload.0;
                let template_cells = app.project.scenes[i].template.cell_count();
                for (k, id) in ids.iter().take(template_cells - ci).enumerate() {
                    app.project.set_cell_media(i, ci + k, *id);
                }
                app.select_scene(i, false, false);
                app.cell = ci;
            }
            _ => {
                let at = app.project.scenes.len();
                app.project.insert_images(at, &payload.0, Template::Single);
            }
        }
    }

    // Overlays sit on top: click selects, drag moves, wheel resizes.
    let overlay_rects: Vec<(usize, Rect)> = app
        .project
        .overlays
        .iter()
        .enumerate()
        .filter(|(_, o)| o.start_ms <= app.playhead && app.playhead < o.end_ms)
        .filter_map(|(k, o)| {
            let r = app.preview.renderer.overlay_bounds(&app.project, app.assets.images.as_ref(), o, pw, ph)?;
            Some((k, Rect::from_min_size(frame.min + Vec2::new(r.x, r.y) * scale, Vec2::new(r.w, r.h) * scale)))
        })
        .collect();
    let overlay_under = |pos: Pos2| overlay_rects.iter().rev().find(|(_, r)| r.contains(pos)).map(|(k, _)| *k);
    for (k, r) in &overlay_rects {
        let id = app.project.overlays[*k].id;
        if app.focus == Focus::Overlay(id) {
            painter.rect_stroke(*r, 2.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Outside);
        } else if pointer.is_some_and(|p| overlay_under(p) == Some(*k)) {
            painter.rect_stroke(*r, 2.0, Stroke::new(1.0, Color32::from_white_alpha(140)), StrokeKind::Outside);
        }
    }
    let on_overlay = app.preview.overlay_drag.is_some() || pointer.and_then(overlay_under).is_some();
    if let Some(pos) = pointer
        && let Some(k) = overlay_under(pos)
    {
        let o = &mut app.project.overlays[k];
        if resp.clicked() {
            app.focus = Focus::Overlay(o.id);
        }
        if resp.drag_started() {
            app.focus = Focus::Overlay(o.id);
            app.preview.overlay_drag = Some((o.id, pos, o.x, o.y));
        }
        let scroll = ui.input(|inp| inp.smooth_scroll_delta.y);
        if scroll != 0.0 && resp.hovered() {
            o.size = (o.size * (1.0 + scroll / 400.0)).clamp(0.02, 1.5);
            app.focus = Focus::Overlay(o.id);
        }
    }
    if let Some((id, start, x, y)) = app.preview.overlay_drag {
        if let (Some(pos), true) = (resp.interact_pointer_pos(), resp.dragged())
            && let Some(o) = app.project.overlays.iter_mut().find(|o| o.id == id)
        {
            let d = pos - start;
            o.x = (x + d.x / frame.width()).clamp(0.0, 1.0);
            o.y = (y + d.y / frame.height()).clamp(0.1, 1.3);
        }
        if !resp.dragged() {
            app.preview.overlay_drag = None;
        }
    }

    // Click selects the cell; drag pans the picture; wheel zooms it.
    if let (Some(i), Some(pos), false) = (current, pointer, on_overlay) {
        if resp.clicked()
            && let Some(ci) = hit(pos)
        {
            if app.primary() != Some(i) || app.focus != Focus::Scenes {
                app.selected = vec![app.project.scenes[i].id];
                app.focus = Focus::Scenes;
            }
            app.cell = ci;
        }
        if resp.drag_started()
            && let Some(ci) = hit(pos)
            && let Some(cell) = app.project.scenes[i].cells.get(ci)
            && let Some(img) = cell.media.and_then(|m| app.assets.images.as_ref().image_dims(m))
        {
            app.selected = vec![app.project.scenes[i].id];
            app.focus = Focus::Scenes;
            app.cell = ci;
            let r = cells[ci];
            let rect = mv_core::Rect::new(r.min.x, r.min.y, r.width(), r.height());
            let pl = mv_render::place(cell, mv_core::Motion::None, 0.0, 0.0, rect, img.0, img.1);
            let overflow = ((img.0 * pl.scale - r.width()).max(0.0), (img.1 * pl.scale - r.height()).max(0.0));
            app.preview.pan = Some(PanDrag { scene: i, cell: ci, start: pos, pan: (cell.pan_x, cell.pan_y), overflow });
        }
        let scroll = ui.input(|inp| inp.smooth_scroll_delta.y);
        if scroll != 0.0
            && resp.hovered()
            && let Some(ci) = hit(pos)
            && let Some(cell) = app.project.scenes[i].cells.get_mut(ci)
            && cell.media.is_some()
        {
            cell.zoom = (cell.zoom * (1.0 + scroll / 400.0)).clamp(1.0, 4.0);
            app.cell = ci;
        }
    }
    if let Some(d) = &app.preview.pan {
        if let (Some(pos), true) = (resp.interact_pointer_pos(), resp.dragged()) {
            let delta = pos - d.start;
            if let Some(cell) = app.project.scenes.get_mut(d.scene).and_then(|s| s.cells.get_mut(d.cell)) {
                if d.overflow.0 > 0.5 {
                    cell.pan_x = (d.pan.0 - delta.x * 2.0 / d.overflow.0).clamp(-1.0, 1.0);
                }
                if d.overflow.1 > 0.5 {
                    cell.pan_y = (d.pan.1 - delta.y * 2.0 / d.overflow.1).clamp(-1.0, 1.0);
                }
            }
        }
        if !resp.dragged() {
            app.preview.pan = None;
        }
    }

    transport(app, ui, Rect::from_min_max(Pos2::new(full.min.x, full.max.y - TRANSPORT_H), full.max));
}

fn transport(app: &mut MvApp, ui: &mut egui::Ui, rect: Rect) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 4.0))), |ui| {
        ui.horizontal_centered(|ui| {
            if ui.button("⏮").on_hover_text("처음으로 (Home)").clicked() {
                app.seek(0);
            }
            let label = if app.playback.is_playing() { "⏸" } else { "▶" };
            if ui.add(theme::primary(label).min_size(Vec2::new(44.0, 26.0))).on_hover_text("재생/정지 (Space)").clicked() {
                app.toggle_play();
            }
            ui.label(egui::RichText::new(format_time(app.playhead)).monospace().color(theme::ACCENT));
            ui.label(egui::RichText::new(format!("/ {}", format_time(app.project.total_ms()))).monospace().color(theme::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut app.project.subtitle.enabled, "자막 표시");
                if ui.button("화면 저장").on_hover_text("지금 화면을 출력 크기 PNG로 저장 (썸네일용)").clicked() {
                    save_frame(app);
                }
            });
        });
    });
}

trait ImageDims {
    fn image_dims(&self, id: mv_core::MediaId) -> Option<(f32, f32)>;
}

impl ImageDims for mv_render::ImageCache {
    fn image_dims(&self, id: mv_core::MediaId) -> Option<(f32, f32)> {
        use mv_render::ImageSource;
        self.image(id).map(|p| (p.width() as f32, p.height() as f32))
    }
}

/// Saves the frame under the playhead as a full-size PNG.
fn save_frame(app: &mut MvApp) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("PNG", &["png"])
        .set_file_name(format!("화면 {}.png", format_time(app.playhead).replace(':', "-")))
        .save_file()
    else {
        return;
    };
    match mv_export::save_frame_png(&app.project, app.playhead, &path) {
        Ok(()) => app.set_status(format!("화면을 저장했습니다: {}", path.display())),
        Err(e) => app.set_status(format!("화면 저장 실패: {e}")),
    }
}

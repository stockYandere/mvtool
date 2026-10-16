//! Left panel: imported pictures, music and lyrics.

use eframe::egui::{self, Color32, Rect, Sense, Stroke, StrokeKind, Vec2};
use mv_core::{MediaId, MediaKind, Template};

use crate::app::{Focus, MvApp};
use crate::theme;

/// Drag-and-drop payload: pictures being dragged out of the media panel.
#[derive(Clone)]
pub struct DragMedia(pub Vec<MediaId>);

/// Draws `tex` (aspect `aspect`) cropped to fill `rect`.
pub fn paint_cover(painter: &egui::Painter, rect: Rect, tex: &egui::TextureHandle, aspect: f32, tint: Color32) {
    let target = rect.width() / rect.height().max(1.0);
    let uv = if aspect > target {
        let w = target / aspect;
        Rect::from_min_max(egui::pos2(0.5 - w / 2.0, 0.0), egui::pos2(0.5 + w / 2.0, 1.0))
    } else {
        let h = aspect / target;
        Rect::from_min_max(egui::pos2(0.0, 0.5 - h / 2.0), egui::pos2(1.0, 0.5 + h / 2.0))
    };
    painter.image(tex.id(), rect, uv, tint);
}

pub fn show(app: &mut MvApp, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.strong("미디어");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("폴더").on_hover_text("폴더 안의 사진을 파일명 순서대로 가져옵니다").clicked() {
                app.pick_folder();
            }
            if ui.add(theme::primary("+ 가져오기")).on_hover_text("사진·음악·가사(SRT) · Ctrl+I").clicked() {
                app.pick_files();
            }
        });
    });
    ui.add_space(4.0);

    // Music and lyrics summary rows.
    let music = app.project.audio_track().map(|(_, m)| (m.name.clone(), m.duration_ms));
    let row = |ui: &mut egui::Ui, icon: &str, text: String, active: bool| {
        ui.add(egui::Button::new(format!("{icon}  {text}")).selected(active).min_size(Vec2::new(ui.available_width(), 26.0)))
    };
    let text = match &music {
        Some((name, Some(d))) => format!("{name} · {}", mv_core::srt::format_time(*d)),
        Some((name, None)) => format!("{name} · 불러오는 중"),
        None => "음악 없음 — 파일을 끌어다 놓으세요".into(),
    };
    if row(ui, "♪", text, app.focus == Focus::Music).clicked() && music.is_some() {
        app.focus = Focus::Music;
    }
    let n = app.project.lyrics.len();
    let text = if n > 0 { format!("가사 {n}줄") } else { "가사 없음 — SRT 또는 직접 입력".into() };
    ui.horizontal(|ui| {
        let w = ui.available_width() - 64.0;
        let r = ui.add(egui::Button::new(format!("¶  {text}")).selected(matches!(app.focus, Focus::Lyric(_))).min_size(Vec2::new(w, 26.0)));
        if r.clicked() && n > 0 {
            app.focus = Focus::Lyric(0);
        }
        if ui.add_sized([56.0, 26.0], egui::Button::new("입력")).on_hover_text("가사를 붙여 넣고, 들으면서 Enter로 시간 맞추기").clicked()
        {
            crate::lyrics_tool::open(app);
        }
    });
    ui.separator();

    let images: Vec<(MediaId, String)> =
        app.project.media.iter().filter(|m| m.kind == MediaKind::Image).map(|m| (m.id, m.name.clone())).collect();
    if images.is_empty() {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new("사진을 여기로\n끌어다 놓으세요").color(theme::MUTED).size(15.0));
        });
        return;
    }

    let footer_h = if app.bin_selection.is_empty() { 0.0 } else { 70.0 };
    let tile = 76.0;
    egui::ScrollArea::vertical().max_height(ui.available_height() - footer_h).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            for (idx, (id, name)) in images.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(tile), Sense::click_and_drag());
                let selected = app.bin_selection.contains(id);
                let p = ui.painter();
                p.rect_filled(rect, 6.0, theme::TRACK);
                if let Some((tex, aspect)) = app.assets.thumb(*id) {
                    paint_cover(p, rect.shrink(2.0), tex, *aspect, Color32::WHITE);
                } else if let Some(err) = app.assets.failed.get(id) {
                    p.text(rect.center(), egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(24.0), theme::DANGER);
                    resp.clone().on_hover_text(err);
                } else {
                    p.text(rect.center(), egui::Align2::CENTER_CENTER, "…", egui::FontId::proportional(18.0), theme::MUTED);
                }
                let uses = app.project.scenes.iter().flat_map(|s| &s.cells).filter(|c| c.media == Some(*id)).count();
                if uses > 0 {
                    let badge = Rect::from_min_size(rect.right_top() + Vec2::new(-22.0, 4.0), Vec2::new(18.0, 16.0));
                    p.rect_filled(badge, 4.0, Color32::from_black_alpha(180));
                    p.text(badge.center(), egui::Align2::CENTER_CENTER, uses.to_string(), egui::FontId::proportional(11.0), theme::ACCENT);
                }
                let stroke = if selected { Stroke::new(2.5, theme::ACCENT) } else { Stroke::new(1.0, Color32::from_gray(60)) };
                p.rect_stroke(rect, 6.0, stroke, StrokeKind::Inside);

                if resp.clicked() {
                    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                    if shift && let Some(anchor) = app.bin_selection.last().and_then(|a| images.iter().position(|(i, _)| i == a)) {
                        for (i, _) in &images[anchor.min(idx)..=anchor.max(idx)] {
                            if !app.bin_selection.contains(i) {
                                app.bin_selection.push(*i);
                            }
                        }
                    } else if ctrl {
                        if selected {
                            app.bin_selection.retain(|x| x != id);
                        } else {
                            app.bin_selection.push(*id);
                        }
                    } else {
                        app.bin_selection = vec![*id];
                    }
                }
                if resp.drag_started() && !selected {
                    app.bin_selection = vec![*id];
                }
                if resp.dragged() {
                    resp.dnd_set_drag_payload(DragMedia(app.bin_selection.clone()));
                }
                // Hover "+" (or double-click): put it right after the scene at the playhead.
                if resp.hovered() || resp.double_clicked() {
                    let plus = Rect::from_min_size(rect.left_bottom() + Vec2::new(4.0, -26.0), Vec2::splat(22.0));
                    let over_plus = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| plus.contains(p));
                    let p = ui.painter();
                    p.circle_filled(plus.center(), 11.0, if over_plus { theme::ACCENT } else { Color32::from_black_alpha(190) });
                    p.text(
                        plus.center(),
                        egui::Align2::CENTER_CENTER,
                        "+",
                        egui::FontId::proportional(16.0),
                        if over_plus { Color32::BLACK } else { Color32::WHITE },
                    );
                    if (resp.clicked() && over_plus) || resp.double_clicked() {
                        let ids = if selected && app.bin_selection.len() > 1 { app.bin_selection.clone() } else { vec![*id] };
                        app.insert_at_playhead(&ids);
                    }
                }
                let ids_for_menu = if selected { app.bin_selection.clone() } else { vec![*id] };
                resp.context_menu(|ui| {
                    let n = ids_for_menu.len();
                    if ui.button(format!("재생 위치 뒤에 넣기 ({n})")).clicked() {
                        app.insert_at_playhead(&ids_for_menu);
                        ui.close();
                    }
                    if ui.button(format!("타임라인 끝에 넣기 ({n})")).clicked() {
                        let at = app.project.scenes.len();
                        app.project.insert_images(at, &ids_for_menu, Template::Single);
                        ui.close();
                    }
                    if ui.button("요소로 올리기 (캐릭터·스티커)").clicked() {
                        app.add_overlays(&ids_for_menu, app.playhead);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(egui::RichText::new("미디어에서 빼기").color(theme::DANGER)).clicked() {
                        for id in &ids_for_menu {
                            app.project.remove_media(*id);
                        }
                        app.bin_selection.clear();
                        ui.close();
                    }
                });
                resp.on_hover_text(name);
            }
        });
    });

    if !app.bin_selection.is_empty() {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let n = app.bin_selection.len();
            if ui.add(theme::primary(&format!("끝에 추가 ({n})"))).on_hover_text("선택한 사진을 타임라인 끝에 한 장씩 넣습니다").clicked()
            {
                let at = app.project.scenes.len();
                let ids = app.bin_selection.clone();
                let range = app.project.insert_images(at, &ids, Template::Single);
                app.selected = vec![app.project.scenes[range.start].id];
                app.focus = Focus::Scenes;
            }
            if ui.button("요소로 올리기").on_hover_text("재생 위치의 장면 위에 캐릭터·스티커로 올립니다 (투명 PNG 추천)").clicked()
            {
                let ids = app.bin_selection.clone();
                app.add_overlays(&ids, app.playhead);
            }
            if ui.button("삭제").on_hover_text("미디어와 타임라인에서 빼기 (원본 파일은 그대로)").clicked() {
                for id in std::mem::take(&mut app.bin_selection) {
                    app.project.remove_media(id);
                }
            }
            if ui.button("선택 해제").clicked() {
                app.bin_selection.clear();
            }
        });
    }
}

/// Shows what is being dragged next to the pointer.
pub fn paint_drag_preview(app: &MvApp, ctx: &egui::Context) {
    let Some(payload) = egui::DragAndDrop::payload::<DragMedia>(ctx) else { return };
    let Some(pos) = ctx.pointer_interact_pos() else { return };
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("drag_media")));
    let rect = Rect::from_min_size(pos + Vec2::new(12.0, 12.0), Vec2::new(64.0, 48.0));
    if let Some((tex, aspect)) = payload.0.first().and_then(|id| app.assets.thumb(*id)) {
        paint_cover(&painter, rect, tex, *aspect, Color32::from_white_alpha(220));
    }
    painter.rect_stroke(rect, 4.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Outside);
    if payload.0.len() > 1 {
        painter.text(
            rect.right_bottom(),
            egui::Align2::RIGHT_BOTTOM,
            format!("{}장", payload.0.len()),
            egui::FontId::proportional(14.0),
            theme::ACCENT,
        );
    }
}

//! Bottom panel: quick timing actions and the magnetic timeline
//! (scenes, overlays, lyrics, music) with drag to reorder, resize and seek.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use mv_core::{MIN_SCENE_MS, Template, srt::format_time};

use crate::app::{Focus, MvApp};
use crate::assets::PEAK_MS;
use crate::bin::{DragMedia, paint_cover};
use crate::theme;

const LABEL_W: f32 = 56.0;
const RULER_H: f32 = 22.0;
const SCENE_H: f32 = 64.0;
const LYRIC_H: f32 = 28.0;
const LANE_H: f32 = 24.0;
const MUSIC_H: f32 = 40.0;
const ROW_GAP: f32 = 4.0;
const EDGE: f32 = 7.0;

pub struct TimelineState {
    /// Zoom: pixels per second.
    pub pps: f32,
    drag: Option<Drag>,
    fit_next: bool,
    /// Show the frame under the pointer while hovering the timeline (CapCut's skimming).
    pub skimming: bool,
    /// Time under the pointer while skimming.
    pub skim: Option<u64>,
    menu: Option<MenuTarget>,
}

impl Default for TimelineState {
    fn default() -> Self {
        TimelineState { pps: 40.0, drag: None, fit_next: true, skimming: true, skim: None, menu: None }
    }
}

/// What a right-click on the timeline was on.
#[derive(Clone, Copy)]
enum MenuTarget {
    Scene(usize, u64),
    Overlay(u32),
    Lyric(usize),
    Music,
    Empty(u64),
}

#[derive(Clone, Copy)]
enum Drag {
    Seek,
    Resize { index: usize },
    Move { from: usize, to: usize },
    Music { edge: Edge, orig: (u64, u64, u64), grab: u64 },
    Marquee { origin: Pos2 },
    Lyric { index: usize, edge: Edge, orig: (u64, u64), grab: u64 },
    Overlay { id: u32, edge: Edge, orig: (u64, u64), grab: u64 },
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Start,
    End,
    Body,
}

/// New `(start, end)` after dragging `edge` by `delta` ms.
fn drag_range(orig: (u64, u64), edge: Edge, delta: i64) -> (u64, u64) {
    let (s, e) = (orig.0 as i64, orig.1 as i64);
    let min = MIN_SCENE_MS as i64;
    match edge {
        Edge::Start => ((s + delta).clamp(0, e - min) as u64, orig.1),
        Edge::End => (orig.0, (e + delta).max(s + min) as u64),
        Edge::Body => {
            let d = delta.max(-s);
            ((s + d) as u64, (e + d) as u64)
        }
    }
}

fn edge_at(x: f32, x0: f32, x1: f32) -> Edge {
    if (x - x0).abs() <= EDGE && x1 - x0 > EDGE * 2.5 {
        Edge::Start
    } else if (x - x1).abs() <= EDGE {
        Edge::End
    } else {
        Edge::Body
    }
}

/// Packs overlays into lanes so overlapping ones don't cover each other.
fn overlay_lanes(app: &MvApp) -> (Vec<usize>, usize) {
    let mut order: Vec<usize> = (0..app.project.overlays.len()).collect();
    order.sort_by_key(|&i| app.project.overlays[i].start_ms);
    let mut lane_end: Vec<u64> = Vec::new();
    let mut lanes = vec![0; order.len()];
    for i in order {
        let o = &app.project.overlays[i];
        let lane = lane_end.iter().position(|e| *e <= o.start_ms).unwrap_or(lane_end.len());
        if lane == lane_end.len() {
            lane_end.push(0);
        }
        lane_end[lane] = o.end_ms;
        lanes[i] = lane;
    }
    let n = lane_end.len().max(1);
    (lanes, n)
}

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Ruler,
    Scenes,
    Overlays,
    Lyrics,
    Music,
}

type Rows = [(Row, f32, f32); 5];

fn rows(top: f32, lanes: usize) -> Rows {
    let mut y = top;
    let overlay_h = lanes as f32 * LANE_H;
    [(Row::Ruler, RULER_H), (Row::Scenes, SCENE_H), (Row::Overlays, overlay_h), (Row::Lyrics, LYRIC_H), (Row::Music, MUSIC_H)].map(
        |(row, h)| {
            let r = (row, y, y + h);
            y += h + ROW_GAP;
            r
        },
    )
}

fn total_height(lanes: usize) -> f32 {
    let r = rows(0.0, lanes);
    r[4].2
}

pub fn show(app: &mut MvApp, ui: &mut egui::Ui) {
    toolbar(app, ui);
    ui.add_space(2.0);

    let lanes = overlay_lanes(app).1;
    let height = total_height(lanes);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (label_rect, _) = ui.allocate_exact_size(Vec2::new(LABEL_W, height), Sense::hover());
        let p = ui.painter();
        for (row, y0, y1) in rows(label_rect.top(), lanes) {
            let text = match row {
                Row::Ruler => "",
                Row::Scenes => "장면",
                Row::Overlays => "요소",
                Row::Lyrics => "가사",
                Row::Music => "음악",
            };
            p.text(
                Pos2::new(label_rect.left() + 6.0, (y0 + y1) / 2.0),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(12.0),
                theme::MUTED,
            );
        }

        let view_w = ui.available_width();
        if app.tl.fit_next && app.timeline_end() > 0 {
            app.tl.pps = ((view_w - 40.0) / (app.timeline_end() as f32 / 1000.0)).clamp(2.0, 400.0);
            app.tl.fit_next = false;
        }
        egui::ScrollArea::horizontal().id_salt("timeline_scroll").auto_shrink([false, true]).show(ui, |ui| {
            let content_w = (app.timeline_end() as f32 / 1000.0 * app.tl.pps + 160.0).max(view_w);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(content_w, height), Sense::click_and_drag());
            tracks(app, ui, rect, &resp);
        });
    });
}

fn toolbar(app: &mut MvApp, ui: &mut egui::Ui) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let has = !app.project.scenes.is_empty();
        ui.strong("타임라인");
        ui.separator();
        if ui.add_enabled(has, egui::Button::new("나누기")).on_hover_text("재생 위치에서 장면 나누기 (Ctrl+B 또는 S)").clicked()
        {
            app.split();
        }
        if ui.add_enabled(app.primary().is_some(), egui::Button::new("복제")).on_hover_text("Ctrl+D").clicked()
            && let Some(new) = app.primary().and_then(|i| app.project.duplicate_scene(i))
        {
            app.selected = vec![app.project.scenes[new].id];
        }
        if ui.add_enabled(!app.selected.is_empty(), egui::Button::new("삭제")).on_hover_text("Delete").clicked() {
            app.delete_selected();
        }
        if ui.button("글자 넣기").on_hover_text("재생 위치에 제목·문구를 올립니다").clicked() {
            app.add_text();
        }
        ui.separator();
        ui.label(egui::RichText::new("길이 맞추기").color(theme::MUTED));
        let lyrics = !app.project.lyrics.is_empty();
        if ui
            .add_enabled(has && lyrics, egui::Button::new("가사에 맞추기"))
            .on_hover_text(
                "가사가 바뀔 때마다 다음 장면으로. 빈 구간 없이 이어집니다.\n선택한 가사(오른쪽)부터 시작하려면 가사를 먼저 고르세요.",
            )
            .clicked()
        {
            let first = if let Focus::Lyric(i) = app.focus { i } else { 0 };
            let r = app.project.sync_to_lyrics(first);
            let mut msg = format!("가사 {}줄에 장면을 맞췄습니다", r.synced);
            if r.lyrics_left > 0 {
                msg += &format!(" · 사진이 부족해 남은 가사 {}줄은 마지막 장면으로 표시", r.lyrics_left);
            }
            if r.scenes_left > 0 {
                msg += &format!(" · 가사보다 많은 장면 {}개는 길이 유지", r.scenes_left);
            }
            app.set_status(msg);
        }
        let music = app.project.audio_range().is_some();
        if ui
            .add_enabled(has && music, egui::Button::new("음악 길이에 맞추기"))
            .on_hover_text("모든 장면을 같은 길이로, 전체가 음악 길이와 같게")
            .clicked()
        {
            app.project.fit_to_audio();
            app.set_status("영상 길이를 음악에 맞췄습니다");
        }
        let beat = app.project.beat.is_some();
        if ui
            .add_enabled(has && beat, egui::Button::new("박자에 맞추기"))
            .on_hover_text(if beat {
                "장면마다 정한 박자 수만큼"
            } else {
                "음악을 선택하고 BPM을 먼저 정하세요 (자동 감지 가능)"
            })
            .clicked()
        {
            app.project.sync_to_beats(app.beats_per_scene);
            app.set_status(format!("{}박마다 장면이 바뀌도록 맞췄습니다", app.beats_per_scene));
        }
        ui.add(egui::DragValue::new(&mut app.beats_per_scene).range(1..=32).suffix("박"));
        ui.separator();
        egui::ComboBox::from_id_salt("regroup").selected_text(format!("한 화면에: {}", app.regroup_template.label())).show_ui(ui, |ui| {
            for t in Template::ALL {
                ui.selectable_value(&mut app.regroup_template, t, t.label());
            }
        });
        if ui
            .add_enabled(has, egui::Button::new("모두 묶기"))
            .on_hover_text("모든 사진을 순서대로 이 배치로 다시 묶습니다 (전체 길이는 유지)")
            .clicked()
        {
            app.project.regroup(app.regroup_template);
            app.selected.clear();
            app.focus = Focus::Project;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("전체 보기").clicked() {
                app.tl.fit_next = true;
            }
            ui.toggle_value(&mut app.tl.skimming, "훑어보기").on_hover_text("타임라인 위에 마우스를 올리면 그 위치 화면을 미리 봅니다");
            ui.add(egui::Slider::new(&mut app.tl.pps, 2.0..=400.0).logarithmic(true).show_value(false).text("확대"));
        });
    });
}

fn snap(app: &MvApp, ms: u64, pps: f32, alt: bool) -> u64 {
    if alt {
        return ms;
    }
    let tol = (8.0 / pps * 1000.0) as u64;
    let mut best = (tol + 1, ms);
    let mut consider = |t: u64| {
        let d = t.abs_diff(ms);
        if d < best.0 {
            best = (d, t);
        }
    };
    for l in &app.project.lyrics {
        consider(l.start_ms);
        consider(l.end_ms);
    }
    if let Some((_, end)) = app.project.audio_range() {
        consider(end);
    }
    if let Some(b) = app.project.beat.filter(|b| b.bpm > 0.0) {
        let period = 60_000.0 / b.bpm as f64;
        let k = ((ms as f64 - b.offset_ms as f64) / period).round();
        consider((b.offset_ms as f64 + k * period).max(0.0) as u64);
    }
    consider(app.playhead);
    best.1
}

/// Pixel geometry of the scene row for the current project state.
struct Geo {
    starts: Vec<u64>,
    ends: Vec<u64>,
    left: f32,
    pps: f32,
    top: f32,
    bottom: f32,
}

impl Geo {
    fn new(app: &MvApp, rect: Rect, rows: Rows) -> Self {
        let mut t = 0;
        let (mut starts, mut ends) = (Vec::new(), Vec::new());
        for s in &app.project.scenes {
            starts.push(t);
            t += s.duration_ms;
            ends.push(t);
        }
        let (_, top, bottom) = rows[1];
        Geo { starts, ends, left: rect.left(), pps: app.tl.pps, top, bottom }
    }

    fn x(&self, ms: u64) -> f32 {
        self.left + ms as f32 / 1000.0 * self.pps
    }

    fn scene_rect(&self, i: usize) -> Rect {
        Rect::from_min_max(Pos2::new(self.x(self.starts[i]), self.top), Pos2::new(self.x(self.ends[i]), self.bottom))
    }

    fn hit(&self, pos: Pos2) -> Option<usize> {
        (0..self.starts.len()).find(|&i| self.scene_rect(i).expand2(Vec2::new(EDGE / 2.0, 0.0)).contains(pos))
    }

    fn near_end(&self, i: usize, x: f32) -> bool {
        (self.scene_rect(i).right() - x).abs() <= EDGE
    }

    /// Index a scene dropped at `x` would get (ignoring `skip`, the one being moved).
    fn insert_index(&self, x: f32, skip: Option<usize>) -> usize {
        (0..self.starts.len()).filter(|&i| Some(i) != skip && self.scene_rect(i).center().x < x).count()
    }
}

fn tracks(app: &mut MvApp, ui: &mut egui::Ui, rect: Rect, resp: &egui::Response) {
    let pps = app.tl.pps;
    let x_of = |ms: u64| rect.left() + ms as f32 / 1000.0 * pps;
    let ms_of = |x: f32| (((x - rect.left()) / pps * 1000.0).max(0.0)) as u64;
    let (lanes, lane_count) = overlay_lanes(app);
    let rows = rows(rect.top(), lane_count);
    let row_at = |y: f32| rows.iter().find(|(_, a, b)| y >= *a && y < *b).map(|r| r.0);
    let band = |row: Row| {
        let (_, a, b) = rows.iter().find(|r| r.0 == row).copied().unwrap();
        (a, b)
    };
    let geo = Geo::new(app, rect, rows);
    let alt = ui.input(|i| i.modifiers.alt);
    let (oa, _) = band(Row::Overlays);
    let overlay_rect = |i: usize, o: &mv_core::Overlay| {
        let y = oa + lanes[i] as f32 * LANE_H;
        Rect::from_min_max(Pos2::new(x_of(o.start_ms), y + 1.0), Pos2::new(x_of(o.end_ms), y + LANE_H - 1.0))
    };
    let overlay_hit = |project: &mv_core::Project, pos: Pos2| {
        project
            .overlays
            .iter()
            .enumerate()
            .rev()
            .find(|(i, o)| overlay_rect(*i, o).expand2(Vec2::new(EDGE / 2.0, 0.0)).contains(pos))
            .map(|(i, _)| i)
    };
    let lyric_hit = |project: &mv_core::Project, pos: Pos2| {
        project.lyrics.iter().position(|l| (x_of(l.start_ms) - EDGE / 2.0..=x_of(l.end_ms) + EDGE / 2.0).contains(&pos.x))
    };

    // Ctrl + wheel zooms around the pointer.
    if resp.hovered()
        && let Some(pos) = resp.hover_pos()
    {
        let zoom = ui.input(|i| i.zoom_delta());
        if zoom != 1.0 {
            let at = ms_of(pos.x) as f32 / 1000.0;
            let new = (pps * zoom).clamp(2.0, 400.0);
            app.tl.pps = new;
            ui.scroll_with_delta(Vec2::new(-at * (new - pps), 0.0));
        }
    }

    // ---- interaction ----
    if resp.drag_started()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        app.tl.drag = Some(match row_at(origin.y) {
            Some(Row::Scenes) => match geo.hit(origin) {
                Some(i) if geo.near_end(i, origin.x) => Drag::Resize { index: i },
                Some(i) => {
                    if !app.selected.contains(&app.project.scenes[i].id) {
                        app.select_scene(i, false, false);
                    }
                    Drag::Move { from: i, to: i }
                }
                None => Drag::Marquee { origin },
            },
            Some(Row::Music) if app.project.audio.is_some() => {
                let a = app.project.audio.as_ref().unwrap();
                let (s0, e0) = app.project.audio_range().unwrap_or((a.timeline_start_ms, a.timeline_start_ms + 1000));
                let edge = edge_at(origin.x, x_of(s0), x_of(e0));
                app.focus = Focus::Music;
                Drag::Music { edge, orig: (a.timeline_start_ms, a.source_start_ms, e0 - s0), grab: ms_of(origin.x) }
            }
            Some(Row::Lyrics) => match lyric_hit(&app.project, origin) {
                Some(i) => {
                    let l = &app.project.lyrics[i];
                    app.focus = Focus::Lyric(i);
                    let edge = edge_at(origin.x, x_of(l.start_ms), x_of(l.end_ms));
                    Drag::Lyric { index: i, edge, orig: (l.start_ms, l.end_ms), grab: ms_of(origin.x) }
                }
                None => Drag::Marquee { origin },
            },
            Some(Row::Overlays) => match overlay_hit(&app.project, origin) {
                Some(i) => {
                    let o = &app.project.overlays[i];
                    app.focus = Focus::Overlay(o.id);
                    let edge = edge_at(origin.x, x_of(o.start_ms), x_of(o.end_ms));
                    Drag::Overlay { id: o.id, edge, orig: (o.start_ms, o.end_ms), grab: ms_of(origin.x) }
                }
                None => Drag::Marquee { origin },
            },
            Some(Row::Ruler) => Drag::Seek,
            _ => Drag::Marquee { origin },
        });
        if matches!(app.tl.drag, Some(Drag::Seek)) {
            app.playback.stop();
        }
    }
    if let (Some(drag), Some(pos)) = (app.tl.drag, resp.interact_pointer_pos()) {
        match drag {
            Drag::Seek => app.playhead = ms_of(pos.x).min(app.timeline_end()),
            Drag::Resize { index } => {
                let end = snap(app, ms_of(pos.x), pps, alt);
                app.project.set_scene_duration(index, end.saturating_sub(geo.starts[index]).max(MIN_SCENE_MS));
            }
            Drag::Move { from, .. } => app.tl.drag = Some(Drag::Move { from, to: geo.insert_index(pos.x, Some(from)) }),
            Drag::Music { edge, orig, grab } => {
                let available = app.project.audio_track().and_then(|(_, m)| m.duration_ms).unwrap_or(u64::MAX);
                let (t0, s0, len) = (orig.0 as i64, orig.1 as i64, orig.2 as i64);
                let d = ms_of(pos.x) as i64 - grab as i64;
                if let Some(a) = app.project.audio.as_mut() {
                    match edge {
                        Edge::Body => a.timeline_start_ms = (t0 + d).max(0) as u64,
                        // Trim the front: later start in the song and on the timeline.
                        Edge::Start => {
                            let d = d.clamp(-s0.min(t0), len - MIN_SCENE_MS as i64);
                            a.timeline_start_ms = (t0 + d) as u64;
                            a.source_start_ms = (s0 + d) as u64;
                            a.length_ms = Some((len - d) as u64);
                        }
                        Edge::End => {
                            let max = available as i64 - s0;
                            a.length_ms = Some((len + d).clamp(MIN_SCENE_MS as i64, max.max(MIN_SCENE_MS as i64)) as u64);
                        }
                    }
                }
            }
            Drag::Marquee { origin } => {
                let (x0, x1) = (origin.x.min(pos.x), origin.x.max(pos.x));
                let (y0, y1) = (origin.y.min(pos.y), origin.y.max(pos.y));
                let (sa, sb) = band(Row::Scenes);
                if y0 < sb && y1 > sa {
                    app.selected = (0..geo.starts.len())
                        .filter(|&i| {
                            let r = geo.scene_rect(i);
                            r.left() < x1 && r.right() > x0
                        })
                        .map(|i| app.project.scenes[i].id)
                        .collect();
                    app.focus = if app.selected.is_empty() { Focus::Project } else { Focus::Scenes };
                }
            }
            Drag::Lyric { index, edge, orig, grab } => {
                let target = snap(app, (orig.0 as i64 + ms_of(pos.x) as i64 - grab as i64).max(0) as u64, pps, alt);
                let raw = ms_of(pos.x) as i64 - grab as i64;
                let delta = match edge {
                    Edge::End => snap(app, (orig.1 as i64 + raw).max(0) as u64, pps, alt) as i64 - orig.1 as i64,
                    _ => target as i64 - orig.0 as i64,
                };
                if let Some(l) = app.project.lyrics.get_mut(index) {
                    (l.start_ms, l.end_ms) = drag_range(orig, edge, delta);
                }
            }
            Drag::Overlay { id, edge, orig, grab } => {
                let raw = ms_of(pos.x) as i64 - grab as i64;
                let delta = match edge {
                    Edge::End => snap(app, (orig.1 as i64 + raw).max(0) as u64, pps, alt) as i64 - orig.1 as i64,
                    _ => snap(app, (orig.0 as i64 + raw).max(0) as u64, pps, alt) as i64 - orig.0 as i64,
                };
                if let Some(o) = app.project.overlays.iter_mut().find(|o| o.id == id) {
                    (o.start_ms, o.end_ms) = drag_range(orig, edge, delta);
                }
            }
        }
    }
    if resp.drag_stopped() {
        if let Some(Drag::Move { from, to }) = app.tl.drag
            && from != to
        {
            app.project.move_scene(from, to);
            app.set_status("장면 순서를 바꿨습니다");
        }
        if let Some(Drag::Lyric { index, .. }) = app.tl.drag {
            app.focus = Focus::Lyric(app.project.sort_lyrics(index));
        }
        app.tl.drag = None;
    }
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        match row_at(pos.y) {
            Some(Row::Scenes) => match geo.hit(pos) {
                Some(i) => app.select_scene(i, ctrl, shift),
                None => {
                    app.selected.clear();
                    app.focus = Focus::Project;
                    app.seek(ms_of(pos.x));
                }
            },
            Some(Row::Lyrics) => {
                if let Some(i) = app.project.lyrics.iter().position(|l| (x_of(l.start_ms)..=x_of(l.end_ms)).contains(&pos.x)) {
                    app.focus = Focus::Lyric(i);
                    app.seek(app.project.lyrics[i].start_ms);
                } else {
                    app.seek(ms_of(pos.x));
                }
            }
            Some(Row::Music) if app.project.audio.is_some() => app.focus = Focus::Music,
            Some(Row::Overlays) => match overlay_hit(&app.project, pos) {
                Some(i) => {
                    let o = &app.project.overlays[i];
                    let (id, start, end) = (o.id, o.start_ms, o.end_ms);
                    app.focus = Focus::Overlay(id);
                    if !(start..end).contains(&app.playhead) {
                        app.seek(start + (end - start).min(400) / 2);
                    }
                }
                None => app.seek(ms_of(pos.x)),
            },
            _ => app.seek(ms_of(pos.x)),
        }
        if let Some(Row::Lyrics) = row_at(pos.y)
            && resp.double_clicked()
            && lyric_hit(&app.project, pos).is_none()
        {
            let i = app.project.insert_lyric(ms_of(pos.x), 2000, "새 가사");
            app.focus = Focus::Lyric(i);
        }
    }
    // Right-click menu.
    if resp.secondary_clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let at = ms_of(pos.x);
        app.tl.menu = Some(match row_at(pos.y) {
            Some(Row::Scenes) => match geo.hit(pos) {
                Some(i) => {
                    if !app.selected.contains(&app.project.scenes[i].id) {
                        app.select_scene(i, false, false);
                    }
                    MenuTarget::Scene(i, at)
                }
                None => MenuTarget::Empty(at),
            },
            Some(Row::Overlays) => match overlay_hit(&app.project, pos) {
                Some(i) => {
                    let id = app.project.overlays[i].id;
                    app.focus = Focus::Overlay(id);
                    MenuTarget::Overlay(id)
                }
                None => MenuTarget::Empty(at),
            },
            Some(Row::Lyrics) => match lyric_hit(&app.project, pos) {
                Some(i) => {
                    app.focus = Focus::Lyric(i);
                    MenuTarget::Lyric(i)
                }
                None => MenuTarget::Empty(at),
            },
            Some(Row::Music) if app.project.audio.is_some() => MenuTarget::Music,
            _ => MenuTarget::Empty(at),
        });
    }
    resp.context_menu(|ui| context_menu(app, ui));

    // Skimming: preview follows the pointer while hovering.
    app.tl.skim = None;
    if app.tl.skimming
        && app.tl.drag.is_none()
        && !app.playback.is_playing()
        && let Some(pos) = resp.hover_pos()
    {
        app.tl.skim = Some(ms_of(pos.x).min(app.timeline_end()));
    }

    let media_drop = resp.dnd_hover_payload::<DragMedia>().is_some();
    if let Some(payload) = resp.dnd_release_payload::<DragMedia>()
        && let Some(pos) = resp.interact_pointer_pos().or(resp.hover_pos())
    {
        if row_at(pos.y) == Some(Row::Overlays) {
            app.add_overlays(&payload.0, ms_of(pos.x));
        } else {
            let at = geo.insert_index(pos.x, None);
            let range = app.project.insert_images(at, &payload.0, Template::Single);
            app.selected = range.clone().map(|i| app.project.scenes[i].id).collect();
            app.focus = Focus::Scenes;
            app.set_status(format!("사진 {}장을 {}번째 위치에 넣었습니다", payload.0.len(), at + 1));
        }
    }
    if let Some(pos) = resp.hover_pos() {
        let resize = match row_at(pos.y) {
            Some(Row::Scenes) => geo.hit(pos).is_some_and(|i| geo.near_end(i, pos.x)),
            Some(Row::Lyrics) => lyric_hit(&app.project, pos).is_some_and(|i| {
                let l = &app.project.lyrics[i];
                edge_at(pos.x, x_of(l.start_ms), x_of(l.end_ms)) != Edge::Body
            }),
            Some(Row::Overlays) => overlay_hit(&app.project, pos).is_some_and(|i| {
                let o = &app.project.overlays[i];
                edge_at(pos.x, x_of(o.start_ms), x_of(o.end_ms)) != Edge::Body
            }),
            _ => false,
        };
        if resize {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }

    // Keep the playhead visible while playing.
    if app.playback.is_playing() {
        let x = x_of(app.playhead);
        let clip = ui.clip_rect();
        if x > clip.right() - 40.0 || x < clip.left() {
            ui.scroll_to_rect(
                Rect::from_min_size(Pos2::new(x - 20.0, rect.top()), Vec2::new(clip.width() * 0.8, 1.0)),
                Some(egui::Align::Min),
            );
        }
    }

    // ---- painting (geometry again: the interaction above may have changed scenes) ----
    let geo = Geo::new(app, rect, rows);
    let starts = &geo.starts;
    let scene_rect = |i: usize| geo.scene_rect(i);
    let insert_index = |x: f32, skip: Option<usize>| geo.insert_index(x, skip);
    let painter = ui.painter_at(rect);
    let clip = ui.clip_rect();
    for (row, a, b) in rows {
        if row != Row::Ruler {
            painter.rect_filled(Rect::from_min_max(Pos2::new(rect.left(), a), Pos2::new(rect.right(), b)), 4.0, theme::TRACK);
        }
    }

    // Ruler
    let (ra, rb) = band(Row::Ruler);
    let step_s = [0.5f32, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0].into_iter().find(|s| s * pps >= 64.0).unwrap_or(300.0);
    let first = ((clip.left() - rect.left()) / pps / step_s).floor().max(0.0) as i64;
    let last = ((clip.right() - rect.left()) / pps / step_s).ceil() as i64;
    for k in first..=last {
        let s = k as f32 * step_s;
        let x = rect.left() + s * pps;
        painter.line_segment([Pos2::new(x, rb - 6.0), Pos2::new(x, rb)], Stroke::new(1.0, theme::MUTED));
        let label = if step_s < 1.0 {
            format!("{}:{:04.1}", (s / 60.0) as u32, s % 60.0)
        } else {
            format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32)
        };
        painter.text(Pos2::new(x + 3.0, ra + 2.0), Align2::LEFT_TOP, label, FontId::proportional(11.0), theme::MUTED);
    }

    // Scenes
    let aspect = app.project.settings.width as f32 / app.project.settings.height as f32;
    let move_from = if let Some(Drag::Move { from, .. }) = app.tl.drag { Some(from) } else { None };
    for (i, scene) in app.project.scenes.iter().enumerate() {
        let r = scene_rect(i).shrink2(Vec2::new(1.0, 2.0));
        if r.right() < clip.left() || r.left() > clip.right() {
            continue;
        }
        let selected = app.selected.contains(&scene.id);
        painter.rect_filled(r, 5.0, theme::SCENE);
        // Filmstrip of the frame layout.
        let inner = r.shrink(2.0);
        let fw = (inner.height() * aspect).max(8.0);
        let sp = painter.with_clip_rect(inner.intersect(clip));
        let mut x = inner.left();
        let cells = scene.template.rects(scene.ratio);
        while x < inner.right() && x < clip.right() {
            if x + fw >= clip.left() {
                for (ci, c) in cells.iter().enumerate() {
                    let cr = Rect::from_min_size(
                        Pos2::new(x + c.x * fw, inner.top() + c.y * inner.height()),
                        Vec2::new(c.w * fw, c.h * inner.height()),
                    )
                    .shrink(0.5);
                    match scene.cells.get(ci).and_then(|c| c.media).and_then(|m| app.assets.thumb(m)) {
                        Some((tex, a)) => {
                            paint_cover(&sp, cr, tex, *a, if move_from == Some(i) { Color32::from_white_alpha(90) } else { Color32::WHITE })
                        }
                        None => {
                            sp.rect_filled(cr, 0.0, Color32::from_gray(30));
                        }
                    }
                }
            }
            x += fw + 2.0;
        }
        if r.width() > 34.0 {
            let label = format!("{:.1}s", scene.duration_ms as f32 / 1000.0);
            let lr = Rect::from_min_size(r.left_bottom() + Vec2::new(3.0, -17.0), Vec2::new(36.0, 14.0));
            painter.rect_filled(lr, 3.0, Color32::from_black_alpha(170));
            painter.text(lr.center(), Align2::CENTER_CENTER, label, FontId::proportional(10.5), Color32::WHITE);
        }
        if scene.transition.kind != mv_core::TransitionKind::None && i > 0 {
            painter.text(r.left_top() + Vec2::new(2.0, 1.0), Align2::LEFT_TOP, "◆", FontId::proportional(10.0), theme::ACCENT);
        }
        let stroke = if selected { Stroke::new(2.0, theme::ACCENT) } else { Stroke::new(1.0, Color32::from_gray(80)) };
        painter.rect_stroke(r, 5.0, stroke, StrokeKind::Inside);
        // Resize grip
        painter.rect_filled(
            Rect::from_center_size(Pos2::new(r.right() - 3.0, r.center().y), Vec2::new(2.0, 16.0)),
            1.0,
            Color32::from_white_alpha(if selected { 200 } else { 70 }),
        );
    }
    let (sa, sb) = band(Row::Scenes);
    let marker = |at: usize| {
        let x = if at < starts.len() { x_of(starts[at]) } else { x_of(app.project.total_ms()) };
        painter.line_segment([Pos2::new(x, sa - 2.0), Pos2::new(x, sb + 2.0)], Stroke::new(3.0, theme::ACCENT));
    };
    if let Some(Drag::Move { to, from }) = app.tl.drag {
        marker(if to >= from { to + 1 } else { to });
    }
    if media_drop
        && let Some(pos) = resp.hover_pos()
        && row_at(pos.y) != Some(Row::Overlays)
    {
        marker(insert_index(pos.x, None));
    }

    // Overlays (characters, stickers)
    let (oa, ob) = band(Row::Overlays);
    let (lanes, _) = overlay_lanes(app);
    for (i, o) in app.project.overlays.iter().enumerate() {
        let y = oa + lanes[i] as f32 * LANE_H;
        let r = Rect::from_min_max(Pos2::new(x_of(o.start_ms), y + 1.0), Pos2::new(x_of(o.end_ms), y + LANE_H - 1.0));
        if r.right() < clip.left() || r.left() > clip.right() {
            continue;
        }
        painter.rect_filled(r, 4.0, theme::OVERLAY);
        let tp = painter.with_clip_rect(r.shrink(2.0).intersect(clip));
        let mut x = r.left() + 3.0;
        if let Some((tex, a)) = app.assets.thumb(o.media) {
            let tr = Rect::from_min_size(Pos2::new(x, r.top() + 2.0), Vec2::new((r.height() - 4.0) * a.min(2.0), r.height() - 4.0));
            tp.image(tex.id(), tr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            x = tr.right() + 4.0;
        }
        let name = match &o.text {
            Some(t) => format!("T  {}", t.replace('\n', " ")),
            None => app.project.media(o.media).map_or(String::new(), |m| m.name.clone()),
        };
        let label = if o.bounce { format!("{name} ♪") } else { name };
        tp.text(Pos2::new(x, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(11.0), Color32::WHITE);
        if app.focus == Focus::Overlay(o.id) {
            painter.rect_stroke(r, 4.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
        }
    }
    if media_drop
        && let Some(pos) = resp.hover_pos()
        && row_at(pos.y) == Some(Row::Overlays)
    {
        painter.rect_stroke(
            Rect::from_min_max(Pos2::new(rect.left(), oa), Pos2::new(rect.right(), ob)),
            4.0,
            Stroke::new(2.0, theme::ACCENT),
            StrokeKind::Inside,
        );
    }
    if app.project.overlays.is_empty() {
        painter.text(
            Pos2::new(clip.left() + 12.0, (oa + ob) / 2.0),
            Align2::LEFT_CENTER,
            "투명 PNG 캐릭터·스티커를 여기로 끌어다 놓으면 장면 위에 올라갑니다",
            FontId::proportional(12.0),
            theme::MUTED,
        );
    }
    if app.project.scenes.is_empty() {
        painter.text(
            Pos2::new(clip.left() + 12.0, (sa + sb) / 2.0),
            Align2::LEFT_CENTER,
            "사진을 여기로 끌어다 놓으면 순서대로 장면이 됩니다",
            FontId::proportional(13.0),
            theme::MUTED,
        );
    }

    // Lyrics
    let (la, lb) = band(Row::Lyrics);
    for (i, l) in app.project.lyrics.iter().enumerate() {
        let r = Rect::from_min_max(Pos2::new(x_of(l.start_ms), la + 2.0), Pos2::new(x_of(l.end_ms), lb - 2.0));
        if r.right() < clip.left() || r.left() > clip.right() {
            continue;
        }
        let selected = app.focus == Focus::Lyric(i);
        painter.rect_filled(r, 4.0, theme::LYRIC);
        if selected {
            painter.rect_stroke(r, 4.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
        }
        let tp = painter.with_clip_rect(r.shrink(2.0).intersect(clip));
        tp.text(
            r.left_center() + Vec2::new(4.0, 0.0),
            Align2::LEFT_CENTER,
            l.text.replace('\n', " "),
            FontId::proportional(12.0),
            Color32::WHITE,
        );
    }

    if app.project.lyrics.is_empty() {
        painter.text(
            Pos2::new(clip.left() + 12.0, (la + lb) / 2.0),
            Align2::LEFT_CENTER,
            "SRT를 끌어다 놓거나, 미디어의 [가사 입력]으로 직접 넣으세요 (두 번 클릭: 여기에 한 줄 추가)",
            FontId::proportional(12.0),
            theme::MUTED,
        );
    }

    // Music with waveform and beat grid
    let (ma, mb) = band(Row::Music);
    if let Some((track, media)) = app.project.audio_track() {
        let (start, end) = app.project.audio_range().unwrap_or((track.timeline_start_ms, track.timeline_start_ms + 1000));
        let r = Rect::from_min_max(Pos2::new(x_of(start), ma + 2.0), Pos2::new(x_of(end), mb - 2.0));
        painter.rect_filled(r, 4.0, theme::MUSIC);
        if app.focus == Focus::Music {
            painter.rect_stroke(r, 4.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
        }
        if let Some(peaks) = app.assets.peaks.get(&media.id) {
            let mid = r.center().y;
            let half = r.height() / 2.0 - 3.0;
            let x0 = r.left().max(clip.left()) as i32;
            let x1 = r.right().min(clip.right()) as i32;
            for px in x0..x1 {
                let t = ms_of(px as f32).saturating_sub(start) + track.source_start_ms;
                let i = (t / PEAK_MS) as usize;
                let span = ((1000.0 / pps) as u64 / PEAK_MS).max(1) as usize;
                let peak = peaks.get(i..(i + span).min(peaks.len())).map_or(0.0, |s| s.iter().fold(0.0f32, |m, v| m.max(*v)));
                let h = (peak.min(1.0) * half).max(0.5);
                painter.line_segment(
                    [Pos2::new(px as f32, mid - h), Pos2::new(px as f32, mid + h)],
                    Stroke::new(1.0, Color32::from_rgb(140, 220, 180)),
                );
            }
        }
        let tp = painter.with_clip_rect(r.intersect(clip));
        tp.text(r.left_top() + Vec2::new(4.0, 2.0), Align2::LEFT_TOP, &media.name, FontId::proportional(11.0), Color32::WHITE);
        if let Some(b) = app.project.beat.filter(|b| b.bpm > 0.0) {
            let period = 60_000.0 / b.bpm as f64;
            if period as f32 / 1000.0 * pps >= 6.0 {
                let mut t = b.offset_ms as f64;
                while t < end as f64 {
                    let x = x_of(t as u64);
                    if x >= clip.left() && x <= clip.right() {
                        painter.line_segment([Pos2::new(x, ma), Pos2::new(x, ma + 6.0)], Stroke::new(1.0, theme::ACCENT_DIM));
                    }
                    t += period;
                }
            }
        }
    } else {
        painter.text(
            Pos2::new(clip.left() + 12.0, (ma + mb) / 2.0),
            Align2::LEFT_CENTER,
            "음악 파일을 끌어다 놓으세요",
            FontId::proportional(13.0),
            theme::MUTED,
        );
    }

    // Video end and playhead
    let end_x = x_of(app.project.total_ms());
    painter.line_segment([Pos2::new(end_x, sa), Pos2::new(end_x, rect.bottom())], Stroke::new(1.0, Color32::from_white_alpha(60)));
    if let Some(t) = app.tl.skim {
        let x = x_of(t);
        painter.line_segment([Pos2::new(x, ra), Pos2::new(x, rect.bottom())], Stroke::new(1.0, Color32::from_white_alpha(110)));
    }
    if let (Some(Drag::Marquee { origin }), Some(pos)) = (app.tl.drag, resp.interact_pointer_pos()) {
        let r = Rect::from_two_pos(origin, pos);
        painter.rect_filled(r, 2.0, theme::ACCENT.gamma_multiply(0.12));
        painter.rect_stroke(r, 2.0, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
    }
    let px = x_of(app.playhead);
    painter.line_segment([Pos2::new(px, ra), Pos2::new(px, rect.bottom())], Stroke::new(2.0, theme::ACCENT));
    painter.add(egui::Shape::convex_polygon(
        vec![Pos2::new(px - 6.0, ra), Pos2::new(px + 6.0, ra), Pos2::new(px, ra + 9.0)],
        theme::ACCENT,
        Stroke::NONE,
    ));
    if let Some(Drag::Resize { index }) = app.tl.drag {
        let x = x_of(starts[index] + app.project.scenes[index].duration_ms);
        painter.text(
            Pos2::new(x + 6.0, sa + 4.0),
            Align2::LEFT_TOP,
            format_time(app.project.scenes[index].duration_ms),
            FontId::proportional(12.0),
            theme::ACCENT,
        );
    }
}

fn context_menu(app: &mut MvApp, ui: &mut egui::Ui) {
    let Some(target) = app.tl.menu else {
        ui.close();
        return;
    };
    let can_paste = !matches!(app.clipboard, crate::app::Clipboard::Empty);
    match target {
        MenuTarget::Scene(i, at) => {
            if i >= app.project.scenes.len() {
                ui.close();
                return;
            }
            if ui.button("여기서 나누기").clicked() {
                if let Some(k) = app.project.split_at(at) {
                    app.selected = vec![app.project.scenes[k].id];
                }
                ui.close();
            }
            if ui.button("복사  Ctrl+C").clicked() {
                app.copy();
                ui.close();
            }
            if ui.button("잘라내기  Ctrl+X").clicked() {
                app.cut();
                ui.close();
            }
            if ui.add_enabled(can_paste, egui::Button::new("뒤에 붙여넣기  Ctrl+V")).clicked() {
                app.paste();
                ui.close();
            }
            if ui.button("복제  Ctrl+D").clicked() {
                if let Some(k) = app.project.duplicate_scene(i) {
                    app.selected = vec![app.project.scenes[k].id];
                }
                ui.close();
            }
            ui.separator();
            if ui.button("사진 바꾸기…").clicked() {
                let cell = if app.primary() == Some(i) { app.cell } else { 0 };
                app.replace_photo(i, cell);
                ui.close();
            }
            if ui.button("이 길이를 모든 장면에").clicked() {
                let d = app.project.scenes[i].duration_ms;
                for s in &mut app.project.scenes {
                    s.duration_ms = d;
                }
                app.set_status(format!("모든 장면을 {:.1}초로 맞췄습니다", d as f32 / 1000.0));
                ui.close();
            }
            ui.separator();
            if ui.button(egui::RichText::new("삭제  Delete").color(theme::DANGER)).clicked() {
                app.delete_selected();
                ui.close();
            }
        }
        MenuTarget::Overlay(id) => {
            if ui.button("복사  Ctrl+C").clicked() {
                app.focus = Focus::Overlay(id);
                app.copy();
                ui.close();
            }
            if ui.button("영상 끝까지 늘리기").clicked() {
                let end = app.project.total_ms();
                if let Some(o) = app.project.overlays.iter_mut().find(|o| o.id == id) {
                    o.end_ms = end.max(o.start_ms + MIN_SCENE_MS);
                }
                ui.close();
            }
            if ui.button(egui::RichText::new("삭제").color(theme::DANGER)).clicked() {
                app.project.overlays.retain(|o| o.id != id);
                app.focus = Focus::Project;
                ui.close();
            }
        }
        MenuTarget::Lyric(i) => {
            if ui.button("이 가사부터 사진 맞추기").clicked() {
                let r = app.project.sync_to_lyrics(i);
                app.set_status(format!("{}번째 가사부터 장면 {}개를 맞췄습니다", i + 1, r.synced));
                ui.close();
            }
            if ui.button(egui::RichText::new("이 가사 삭제").color(theme::DANGER)).clicked() {
                if i < app.project.lyrics.len() {
                    app.project.lyrics.remove(i);
                }
                app.focus = Focus::Project;
                ui.close();
            }
        }
        MenuTarget::Music => {
            if ui.button("음악 설정 보기").clicked() {
                app.focus = Focus::Music;
                ui.close();
            }
            if ui.button("음악을 처음부터 다시").clicked() {
                if let Some(a) = app.project.audio.as_mut() {
                    (a.timeline_start_ms, a.source_start_ms, a.length_ms) = (0, 0, None);
                }
                ui.close();
            }
        }
        MenuTarget::Empty(at) => {
            if ui.add_enabled(can_paste, egui::Button::new("붙여넣기  Ctrl+V")).clicked() {
                app.paste();
                ui.close();
            }
            if ui.button("여기에 글자 넣기").clicked() {
                app.seek(at);
                app.add_text();
                ui.close();
            }
            if ui.button("여기에 가사 한 줄 넣기").clicked() {
                let k = app.project.insert_lyric(at, 2000, "새 가사");
                app.focus = Focus::Lyric(k);
                ui.close();
            }
            if ui.button("사진·음악 가져오기…").clicked() {
                app.pick_files();
                ui.close();
            }
        }
    }
}

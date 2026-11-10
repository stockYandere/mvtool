//! Right panel: properties of whatever is selected. Every change applies
//! immediately (no Apply button) and is undoable.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2};
use mv_core::{Fit, MIN_SCENE_MS, Motion, Rgba, Template, TransitionKind, srt::format_time};

use crate::app::{Focus, MvApp};
use crate::theme;

pub fn show(app: &mut MvApp, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    match app.focus {
        Focus::Scenes if app.primary().is_some() => scene(app, ui),
        Focus::Music if app.project.audio.is_some() => music(app, ui),
        Focus::Lyric(i) if i < app.project.lyrics.len() => lyric(app, ui, i),
        Focus::Overlay(id) if app.project.overlay_index(id).is_some() => overlay(app, ui, app.project.overlay_index(id).unwrap()),
        _ => project(app, ui),
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(title).strong().color(theme::ACCENT));
    ui.add_space(2.0);
}

fn header(ui: &mut egui::Ui, title: &str, back: bool) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.heading(title);
        if back {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clicked = ui.small_button("프로젝트 설정").clicked();
            });
        }
    });
    clicked
}

fn seconds(ui: &mut egui::Ui, ms: &mut u64, min_ms: u64, max_ms: u64) -> egui::Response {
    let mut s = *ms as f64 / 1000.0;
    let r = ui.add(
        egui::DragValue::new(&mut s).range(min_ms as f64 / 1000.0..=max_ms as f64 / 1000.0).speed(0.02).fixed_decimals(2).suffix(" 초"),
    );
    if r.changed() {
        *ms = (s * 1000.0).round() as u64;
    }
    r
}

/// Small drawing of a template, used as a button face.
fn template_button(ui: &mut egui::Ui, t: Template, selected: bool, aspect: f32) -> egui::Response {
    let h = 30.0;
    let size = Vec2::new((h * aspect).clamp(22.0, 54.0), h);
    let (rect, resp) = ui.allocate_exact_size(size + Vec2::splat(6.0), Sense::click());
    let p = ui.painter();
    let bg = if selected {
        theme::ACCENT_DIM
    } else if resp.hovered() {
        Color32::from_gray(60)
    } else {
        Color32::from_gray(40)
    };
    p.rect_filled(rect, 4.0, bg);
    let inner = Rect::from_center_size(rect.center(), size);
    for c in t.rects(t.default_ratio()) {
        let r = Rect::from_min_size(
            Pos2::new(inner.left() + c.x * inner.width(), inner.top() + c.y * inner.height()),
            Vec2::new(c.w * inner.width(), c.h * inner.height()),
        )
        .shrink(1.0);
        p.rect_filled(r, 1.0, if selected { theme::ACCENT } else { Color32::from_gray(150) });
    }
    resp.on_hover_text(t.label())
}

fn scene(app: &mut MvApp, ui: &mut egui::Ui) {
    let indices = app.selected_indices();
    let i = app.primary().unwrap();
    let n = app.project.scenes.len();
    let title = if indices.len() > 1 { format!("장면 {}개 선택", indices.len()) } else { format!("장면 {} / {n}", i + 1) };
    if header(ui, &title, true) {
        app.selected.clear();
        app.focus = Focus::Project;
        return;
    }
    ui.label(egui::RichText::new(format!("시작 {}", format_time(app.project.scene_start_ms(i)))).color(theme::MUTED));

    section(ui, "길이");
    let mut d = app.project.scenes[i].duration_ms;
    if seconds(ui, &mut d, MIN_SCENE_MS, 600_000).changed() {
        for &k in &indices {
            app.project.set_scene_duration(k, d);
        }
    }
    if indices.len() > 1 {
        ui.label(egui::RichText::new("선택한 모든 장면에 적용됩니다").small().color(theme::MUTED));
    }
    if ui.small_button("모든 장면을 이 길이로").clicked() {
        for s in &mut app.project.scenes {
            s.duration_ms = d.max(MIN_SCENE_MS);
        }
        app.set_status(format!("모든 장면을 {:.1}초로 맞췄습니다", d as f32 / 1000.0));
    }

    section(ui, "한 화면에 넣을 사진 배치");
    let aspect = app.project.settings.width as f32 / app.project.settings.height as f32;
    let current = app.project.scenes[i].template;
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        for t in Template::ALL {
            if template_button(ui, t, t == current, aspect).clicked() {
                chosen = Some(t);
            }
        }
    });
    if let Some(t) = chosen {
        // Later scenes first: changing a template may insert scenes after it.
        let ids: Vec<_> = indices.iter().map(|&k| app.project.scenes[k].id).collect();
        for id in ids.iter().rev() {
            if let Some(k) = app.project.scene_index(*id) {
                app.project.set_template(k, t);
            }
        }
        // Fill new empty cells with the following pictures (earlier scenes first).
        let mut pulled = 0;
        for id in &ids {
            if let Some(k) = app.project.scene_index(*id) {
                pulled += app.project.fill_from_next(k);
            }
        }
        app.selected.retain(|id| app.project.scene_index(*id).is_some());
        app.cell = 0;
        app.set_status(if pulled > 0 {
            format!("배치를 바꾸고 다음 사진 {pulled}장을 빈 칸으로 가져왔습니다 (뒤 장면 시간은 그대로)")
        } else {
            "배치를 바꿨습니다. 칸보다 사진이 많으면 뒤에 장면이 추가됩니다.".to_string()
        });
    }
    let scene = &mut app.project.scenes[i];
    if scene.template.uses_ratio() {
        ui.add(egui::Slider::new(&mut scene.ratio, 0.2..=0.8).text("나누는 위치").show_value(false));
    }

    // Cells
    let cell_count = scene.template.cell_count();
    if cell_count > 1 {
        section(ui, "칸");
        ui.horizontal(|ui| {
            for c in 0..cell_count {
                let filled = scene.cells.get(c).and_then(|x| x.media).is_some();
                let label = if filled { format!("{}", c + 1) } else { format!("{} (빈 칸)", c + 1) };
                if ui.selectable_label(app.cell == c, label).clicked() {
                    app.cell = c;
                }
            }
        });
    } else {
        section(ui, "사진");
    }
    let c = app.cell.min(cell_count - 1);
    if scene.cells.len() <= c {
        scene.cells.resize_with(c + 1, Default::default);
    }
    let media_name = scene.cells[c].media.and_then(|m| app.project.media.iter().find(|x| x.id == m)).map(|m| m.name.clone());
    let scene = &mut app.project.scenes[i];
    let cell = &mut scene.cells[c];
    match media_name {
        Some(name) => {
            ui.label(egui::RichText::new(name).color(theme::MUTED));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut cell.fit, Fit::Cover, "꽉 채우기");
                ui.selectable_value(&mut cell.fit, Fit::Contain, "전체 보이기");
            });
            ui.add(egui::Slider::new(&mut cell.zoom, 1.0..=4.0).text("확대").fixed_decimals(2));
            ui.add(egui::Slider::new(&mut cell.pan_x, -1.0..=1.0).text("좌우").show_value(false));
            ui.add(egui::Slider::new(&mut cell.pan_y, -1.0..=1.0).text("상하").show_value(false));
            let mut replace = false;
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("가운데로").clicked() {
                    cell.pan_x = 0.0;
                    cell.pan_y = 0.0;
                    cell.zoom = 1.0;
                }
                if ui.small_button("90° 돌리기").clicked() {
                    cell.rotate = (cell.rotate + 1) % 4;
                }
                replace = ui.small_button("사진 바꾸기…").clicked();
                if ui.small_button("칸 비우기").clicked() {
                    cell.media = None;
                }
            });
            ui.label(egui::RichText::new("미리보기에서 드래그로 위치, 휠로 확대").small().color(theme::MUTED));

            section(ui, "움직임 (줌·팬)");
            let mut motion = cell.motion;
            egui::ComboBox::from_id_salt("motion").selected_text(motion.label()).show_ui(ui, |ui| {
                for m in Motion::ALL {
                    ui.selectable_value(&mut motion, m, m.label());
                }
            });
            cell.motion = motion;
            if motion == Motion::Custom {
                ui.label(
                    egui::RichText::new("재생 위치를 장면 앞쪽에 두면 시작 화면, 뒤쪽에 두면 끝 화면을 미리보기에서 끌기·휠로 맞춥니다.")
                        .small()
                        .color(theme::MUTED),
                );
            }
            let custom = motion == Motion::Custom;
            if ui.small_button("모든 장면에 같은 움직임").clicked() {
                for s in &mut app.project.scenes {
                    for c in &mut s.cells {
                        c.motion = motion;
                    }
                }
            }
            let start = app.project.scene_start_ms(i);
            let dur = app.project.scenes[i].duration_ms;
            if custom {
                ui.horizontal(|ui| {
                    if ui.button("시작 화면 보기").clicked() {
                        app.seek(start);
                    }
                    if ui.button("끝 화면 보기").clicked() {
                        app.seek(start + dur.saturating_sub(1));
                    }
                });
            }
            if replace {
                app.replace_photo(i, c);
            }
        }
        None => {
            ui.label(egui::RichText::new("빈 칸입니다. 왼쪽 미디어에서 사진을 미리보기의 이 칸으로 끌어다 놓으세요.").color(theme::MUTED));
        }
    }

    section(ui, "앞 장면에서 넘어오는 효과");
    let mut tr = app.project.scenes[i].transition;
    egui::ComboBox::from_id_salt("transition").selected_text(tr.kind.label()).show_ui(ui, |ui| {
        for k in TransitionKind::ALL {
            ui.selectable_value(&mut tr.kind, k, k.label());
        }
    });
    if tr.kind != TransitionKind::None {
        if tr.duration_ms == 0 {
            tr.duration_ms = 400;
        }
        let max = app.project.scenes[i].duration_ms.min(3000);
        seconds(ui, &mut tr.duration_ms, 50, max.max(50));
    }
    for &k in &indices {
        app.project.scenes[k].transition = tr;
    }
    if ui.small_button("모든 장면에 적용").clicked() {
        app.project.set_all_transitions(tr);
    }

    section(ui, "필터 · 색 보정");
    let own = app.project.scenes[i].look.is_some();
    let mut look = app.project.scenes[i].look.unwrap_or(app.project.settings.look);
    if look_editor(ui, &mut look) {
        for &k in &indices {
            app.project.scenes[k].look = Some(look);
        }
    }
    ui.horizontal(|ui| {
        if ui.small_button("모든 장면에 적용").clicked() {
            app.project.settings.look = look;
            for s in &mut app.project.scenes {
                s.look = None;
            }
            app.set_status("모든 장면에 같은 필터를 적용했습니다");
        }
        if own && ui.small_button("프로젝트 기본으로").clicked() {
            for &k in &indices {
                app.project.scenes[k].look = None;
            }
        }
    });
}

/// Filter grid plus adjustment sliders. Returns whether anything changed.
fn look_editor(ui: &mut egui::Ui, look: &mut mv_core::Look) -> bool {
    let before = *look;
    ui.horizontal_wrapped(|ui| {
        for f in mv_core::Filter::ALL {
            ui.selectable_value(&mut look.filter, f, f.label());
        }
    });
    if look.filter != mv_core::Filter::None {
        ui.add(egui::Slider::new(&mut look.strength, 0.0..=1.0).text("필터 강도").show_value(false));
    }
    for (v, name) in
        [(&mut look.brightness, "밝기"), (&mut look.contrast, "대비"), (&mut look.saturation, "채도"), (&mut look.warmth, "색온도")]
    {
        ui.add(egui::Slider::new(v, -1.0..=1.0).text(name).show_value(false));
    }
    if !look.is_neutral() && ui.small_button("원래대로").clicked() {
        *look = mv_core::Look::default();
    }
    *look != before
}

fn color(ui: &mut egui::Ui, c: &mut Rgba, label: &str) {
    ui.horizontal(|ui| {
        let mut rgb = [c.0, c.1, c.2];
        ui.color_edit_button_srgb(&mut rgb);
        *c = Rgba(rgb[0], rgb[1], rgb[2], c.3);
        ui.label(label);
    });
}

fn project(app: &mut MvApp, ui: &mut egui::Ui) {
    header(ui, "프로젝트", false);
    let s = &mut app.project.settings;

    section(ui, "화면 비율");
    ui.horizontal_wrapped(|ui| {
        for &(name, w, h) in mv_core::ASPECT_PRESETS {
            if ui.selectable_label(s.width == w && s.height == h, name).clicked() {
                s.width = w;
                s.height = h;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut s.width).range(64..=4096).suffix(" px"));
        ui.label("×");
        ui.add(egui::DragValue::new(&mut s.height).range(64..=4096).suffix(" px"));
    });
    ui.horizontal(|ui| {
        ui.label("fps");
        for f in [24, 30, 60] {
            ui.selectable_value(&mut s.fps, f, f.to_string());
        }
    });

    section(ui, "필터 · 색 보정 (모든 장면)");
    let mut look = app.project.settings.look;
    if look_editor(ui, &mut look) {
        app.project.settings.look = look;
    }
    let s = &mut app.project.settings;

    section(ui, "장면 기본값");
    ui.horizontal(|ui| {
        ui.label("새 장면 길이");
        seconds(ui, &mut s.default_scene_ms, MIN_SCENE_MS, 60_000);
    });
    ui.add(egui::Slider::new(&mut s.motion_amount, 0.0..=0.25).text("움직임 강도").show_value(false));
    ui.add(egui::Slider::new(&mut s.cell_gap, 0.0..=0.06).text("칸 사이 간격").show_value(false));
    ui.add(egui::Slider::new(&mut s.cell_radius, 0.0..=0.3).text("모서리 둥글게").show_value(false));
    color(ui, &mut s.background, "배경·간격 색");

    section(ui, "자막");
    let st = &mut app.project.subtitle;
    ui.checkbox(&mut st.enabled, "자막 표시");
    ui.horizontal_wrapped(|ui| {
        use mv_core::Rgba as C;
        let presets: [(&str, C, C, f32, Option<C>); 6] = [
            ("기본", C(255, 255, 255, 255), C(0, 0, 0, 255), 0.14, None),
            ("노란 자막", C(255, 221, 0, 255), C(0, 0, 0, 255), 0.14, None),
            ("검은 상자", C(255, 255, 255, 255), C(0, 0, 0, 0), 0.0, Some(C(0, 0, 0, 170))),
            ("흰 상자", C(20, 20, 20, 255), C(0, 0, 0, 0), 0.0, Some(C(255, 255, 255, 225))),
            ("네온", C(150, 255, 245, 255), C(255, 0, 170, 255), 0.2, None),
            ("얇은 테두리", C(255, 255, 255, 255), C(0, 0, 0, 255), 0.06, None),
        ];
        for (name, color, outline, width, boxed) in presets {
            if ui.small_button(name).clicked() {
                (st.color, st.outline, st.outline_width, st.box_color) = (color, outline, width, boxed);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("나타나기");
        egui::ComboBox::from_id_salt("sub_anim").selected_text(st.anim.label()).show_ui(ui, |ui| {
            for a in mv_core::TextAnim::ALL {
                ui.selectable_value(&mut st.anim, a, a.label());
            }
        });
    });
    ui.add(egui::Slider::new(&mut st.size, 0.025..=0.12).text("글자 크기").show_value(false));
    ui.add(egui::Slider::new(&mut st.bottom, 0.02..=0.5).text("아래 여백").show_value(false));
    ui.add(egui::Slider::new(&mut st.outline_width, 0.0..=0.3).text("테두리 두께").show_value(false));
    let fonts = app.fonts.lock().unwrap().clone();
    let current = match &st.font {
        None => "나눔고딕 (기본)".to_string(),
        Some(p) => fonts
            .as_ref()
            .and_then(|f| f.iter().find(|(_, path)| path.to_string_lossy() == *p).map(|(n, _)| n.clone()))
            .unwrap_or_else(|| std::path::Path::new(p).file_name().map_or(p.clone(), |n| n.to_string_lossy().into_owned())),
    };
    ui.horizontal(|ui| {
        ui.label("글꼴");
        egui::ComboBox::from_id_salt("font").selected_text(current).width(180.0).height(320.0).show_ui(ui, |ui| {
            if ui.selectable_label(st.font.is_none(), "나눔고딕 (기본)").clicked() {
                st.font = None;
            }
            match &fonts {
                None => {
                    ui.label(egui::RichText::new("글꼴 찾는 중…").color(theme::MUTED));
                }
                Some(list) => {
                    for (name, path) in list {
                        let p = path.to_string_lossy().into_owned();
                        if ui.selectable_label(st.font.as_deref() == Some(p.as_str()), name).clicked() {
                            st.font = Some(p);
                        }
                    }
                }
            }
        });
        if ui.small_button("파일…").on_hover_text("TTF / OTF / TTC 글꼴 파일 고르기").clicked()
            && let Some(p) = rfd::FileDialog::new().add_filter("글꼴", &["ttf", "otf", "ttc"]).pick_file()
        {
            st.font = Some(p.to_string_lossy().into_owned());
        }
    });
    if st.font.is_none() {
        ui.checkbox(&mut st.bold, "굵게");
    }
    color(ui, &mut st.color, "글자 색");
    color(ui, &mut st.outline, "테두리 색");
    let mut boxed = st.box_color.is_some();
    if ui.checkbox(&mut boxed, "글자 뒤 상자").changed() {
        st.box_color = boxed.then_some(Rgba(0, 0, 0, 150));
    }
    if let Some(b) = &mut st.box_color {
        color(ui, b, "상자 색");
    }

    section(ui, "도움말");
    ui.label(
        egui::RichText::new(
            "1. 사진·음악·SRT를 창에 끌어다 놓기\n2. 아래 '가사에 맞추기' 또는 '음악 길이에 맞추기'\n3. 장면을 눌러 배치·움직임 조정\n4. MP4 내보내기",
        )
        .color(theme::MUTED),
    );
}

fn music(app: &mut MvApp, ui: &mut egui::Ui) {
    if header(ui, "음악", true) {
        app.focus = Focus::Project;
        return;
    }
    let (name, dur, id) = {
        let (_, m) = app.project.audio_track().unwrap();
        (m.name.clone(), m.duration_ms, m.id)
    };
    ui.label(egui::RichText::new(format!("{name} · {}", dur.map_or("불러오는 중".into(), format_time))).color(theme::MUTED));
    let a = app.project.audio.as_mut().unwrap();

    section(ui, "위치");
    ui.horizontal(|ui| {
        ui.label("영상에서 시작");
        seconds(ui, &mut a.timeline_start_ms, 0, 3_600_000);
    });
    ui.horizontal(|ui| {
        ui.label("원본에서 건너뛰기");
        seconds(ui, &mut a.source_start_ms, 0, dur.unwrap_or(3_600_000));
    });
    ui.label(egui::RichText::new("타임라인에서 음악을 끌어 옮길 수도 있습니다").small().color(theme::MUTED));

    section(ui, "소리");
    ui.add(egui::Slider::new(&mut a.volume, 0.0..=1.5).text("볼륨"));
    ui.horizontal(|ui| {
        ui.label("시작 페이드인");
        seconds(ui, &mut a.fade_in_ms, 0, 10_000);
    });
    ui.horizontal(|ui| {
        ui.label("끝 페이드아웃");
        seconds(ui, &mut a.fade_out_ms, 0, 10_000);
    });
    ui.label(egui::RichText::new("타임라인에서 음악 양끝을 끌면 앞뒤를 자를 수 있습니다").small().color(theme::MUTED));

    section(ui, "박자 (BPM)");
    let mut beat = app.project.beat.unwrap_or(mv_core::Beat { bpm: 120.0, offset_ms: 0, in_file: false });
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("BPM");
        changed |= ui.add(egui::DragValue::new(&mut beat.bpm).range(40.0..=240.0).speed(0.1).fixed_decimals(1)).changed();
        ui.label("첫 박자");
        changed |= seconds(ui, &mut beat.offset_ms, 0, 60_000).changed();
    });
    if changed {
        app.project.beat = Some(beat);
    }
    ui.horizontal(|ui| {
        let audio = app.assets.audio.get(&id).cloned();
        if ui.add_enabled(audio.is_some(), egui::Button::new("자동 감지")).clicked() {
            match audio.as_deref().and_then(mv_media::detect_bpm) {
                Some((bpm, offset_ms)) => {
                    let start = app.project.audio.as_ref().map_or(0, |a| a.timeline_start_ms as i64 - a.source_start_ms as i64);
                    let period = 60_000.0 / bpm as f64;
                    // Beat time on the timeline, moved to the first beat at or after 0.
                    let mut t = start as f64 + offset_ms as f64;
                    t -= (t / period).floor() * period;
                    app.project.beat = Some(mv_core::Beat { bpm, offset_ms: t.round() as u64, in_file: false });
                    app.set_status(format!("BPM {bpm:.1}로 추정했습니다. 박자 표시(초록 눈금)를 확인하세요."));
                }
                None => app.set_status("박자를 찾지 못했습니다. BPM을 직접 입력하세요."),
            }
        }
        if ui.button("재생 위치를 첫 박자로").clicked() {
            beat.offset_ms = app.playhead;
            app.project.beat = Some(beat);
        }
    });

    ui.add_space(12.0);
    if ui.button(egui::RichText::new("음악 빼기").color(theme::DANGER)).clicked() {
        app.project.remove_media(id);
        app.focus = Focus::Project;
    }
}

fn lyric(app: &mut MvApp, ui: &mut egui::Ui, i: usize) {
    let n = app.project.lyrics.len();
    if header(ui, &format!("가사 {} / {n}", i + 1), true) {
        app.focus = Focus::Project;
        return;
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(i > 0, egui::Button::new("◀ 이전")).clicked() {
            app.focus = Focus::Lyric(i - 1);
            app.seek(app.project.lyrics[i - 1].start_ms);
        }
        if ui.add_enabled(i + 1 < n, egui::Button::new("다음 ▶")).clicked() {
            app.focus = Focus::Lyric(i + 1);
            app.seek(app.project.lyrics[i + 1].start_ms);
        }
    });
    let l = &mut app.project.lyrics[i];
    section(ui, "내용");
    ui.add(egui::TextEdit::multiline(&mut l.text).desired_rows(3).desired_width(f32::INFINITY));
    section(ui, "시간");
    let (mut s, mut e) = (l.start_ms, l.end_ms);
    ui.horizontal(|ui| {
        ui.label("시작");
        seconds(ui, &mut s, 0, e.saturating_sub(MIN_SCENE_MS));
    });
    ui.horizontal(|ui| {
        ui.label("끝");
        seconds(ui, &mut e, s + MIN_SCENE_MS, 86_400_000);
    });
    let playhead = app.playhead;
    ui.horizontal(|ui| {
        if ui.small_button("재생 위치를 시작으로").clicked() && playhead + MIN_SCENE_MS < e {
            s = playhead;
        }
        if ui.small_button("재생 위치를 끝으로").clicked() && playhead > s + MIN_SCENE_MS {
            e = playhead;
        }
    });
    let l = &mut app.project.lyrics[i];
    if (l.start_ms, l.end_ms) != (s, e) {
        (l.start_ms, l.end_ms) = (s, e);
        app.focus = Focus::Lyric(app.project.sort_lyrics(i));
    }

    ui.add_space(8.0);
    ui.label(egui::RichText::new("'가사에 맞추기'를 누르면 이 가사부터 첫 장면이 시작됩니다").small().color(theme::MUTED));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("가사 다시 입력").on_hover_text("붙여 넣고 들으면서 Enter로 시간 맞추기").clicked() {
            crate::lyrics_tool::open(app);
        }
        if ui.button("SRT로 저장").clicked()
            && let Some(p) = rfd::FileDialog::new().add_filter("SRT", &["srt"]).set_file_name("가사.srt").save_file()
        {
            match std::fs::write(&p, mv_core::srt::write_srt(&app.project.lyrics)) {
                Ok(()) => app.set_status(format!("저장했습니다: {}", p.display())),
                Err(e) => app.set_status(format!("저장 실패: {e}")),
            }
        }
        if ui.button(egui::RichText::new("이 가사 삭제").color(theme::DANGER)).clicked() {
            app.project.lyrics.remove(i);
            app.focus = if app.project.lyrics.is_empty() { Focus::Project } else { Focus::Lyric(i.min(app.project.lyrics.len() - 1)) };
        }
    });
}

fn overlay(app: &mut MvApp, ui: &mut egui::Ui, i: usize) {
    let is_text = app.project.overlays[i].text.is_some();
    if header(ui, if is_text { "글자" } else { "요소" }, true) {
        app.focus = Focus::Project;
        return;
    }
    if let Some(text) = app.project.overlays[i].text.as_mut() {
        ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY));
        let o = &mut app.project.overlays[i];
        color(ui, &mut o.color, "글자 색");
        ui.label(egui::RichText::new("글꼴과 테두리는 프로젝트의 자막 설정을 따릅니다").small().color(theme::MUTED));
    } else {
        let media = app.project.overlays[i].media;
        let name = app.project.media(media).map_or(String::new(), |m| m.name.clone());
        ui.horizontal(|ui| {
            if let Some((tex, aspect)) = app.assets.thumb(media) {
                ui.image((tex.id(), Vec2::new(48.0 * aspect.min(2.0), 48.0)));
            }
            ui.label(egui::RichText::new(name).color(theme::MUTED));
        });
    }

    section(ui, "시간");
    let total = app.project.total_ms();
    let scene_end = app.project.scene_at(app.playhead).map(|(k, _)| app.project.scene_start_ms(k) + app.project.scenes[k].duration_ms);
    let playhead = app.playhead;
    let o = &mut app.project.overlays[i];
    let (mut start, mut end) = (o.start_ms, o.end_ms);
    ui.horizontal(|ui| {
        ui.label("시작");
        seconds(ui, &mut start, 0, end.saturating_sub(MIN_SCENE_MS));
        ui.label("끝");
        seconds(ui, &mut end, start + MIN_SCENE_MS, 86_400_000);
    });
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("재생 위치부터").clicked() {
            let len = end - start;
            start = playhead;
            end = playhead + len;
        }
        if let Some(e) = scene_end.filter(|e| *e > start)
            && ui.small_button("이 장면 끝까지").clicked()
        {
            end = e;
        }
        if total > start && ui.small_button("영상 끝까지").clicked() {
            end = total;
        }
    });
    (o.start_ms, o.end_ms) = (start, end.max(start + MIN_SCENE_MS));

    section(ui, "위치 · 크기");
    if is_text {
        ui.add(egui::Slider::new(&mut o.size, 0.02..=0.3).text("글자 크기").show_value(false));
        ui.add(egui::Slider::new(&mut o.x, 0.0..=1.0).text("좌우").show_value(false));
        ui.add(egui::Slider::new(&mut o.y, 0.05..=1.0).text("위아래").show_value(false));
    } else {
        ui.add(egui::Slider::new(&mut o.size, 0.05..=1.5).text("크기").show_value(false));
        ui.add(egui::Slider::new(&mut o.x, 0.0..=1.0).text("좌우").show_value(false));
        ui.add(egui::Slider::new(&mut o.y, 0.1..=1.3).text("발 위치").show_value(false));
        ui.checkbox(&mut o.flip, "좌우 뒤집기");
    }
    ui.label(egui::RichText::new("미리보기에서 끌어 옮기고, 휠로 크기 조절").small().color(theme::MUTED));

    ui.add(egui::Slider::new(&mut o.rotation, -180.0..=180.0).text("회전").suffix("°"));

    section(ui, "움직임");
    ui.horizontal(|ui| {
        ui.label("나타나기");
        egui::ComboBox::from_id_salt("ov_anim").selected_text(o.anim.label()).show_ui(ui, |ui| {
            for a in mv_core::TextAnim::ALL {
                if a != mv_core::TextAnim::Typewriter || is_text {
                    ui.selectable_value(&mut o.anim, a, a.label());
                }
            }
        });
    });
    ui.checkbox(&mut o.bounce, "박자에 맞춰 통통 튀기");
    if o.bounce {
        ui.add(egui::Slider::new(&mut o.bounce_strength, 0.01..=0.3).text("세기").show_value(false));
    }
    ui.horizontal(|ui| {
        ui.label("나타나기/사라지기");
        seconds(ui, &mut o.fade_ms, 0, 3000);
    });
    let bounce = o.bounce;
    if bounce {
        match app.project.beat {
            Some(b) => {
                ui.label(egui::RichText::new(format!("BPM {:.1} (음악 설정)", b.bpm)).small().color(theme::MUTED));
            }
            None => {
                ui.label(egui::RichText::new("BPM이 없어 120으로 튑니다.").small().color(theme::MUTED));
                if app.project.audio.is_some() && ui.small_button("음악에서 BPM 정하기").clicked() {
                    app.focus = Focus::Music;
                }
            }
        }
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if ui.button("복제").clicked() {
            let mut copy = app.project.overlays[i].clone();
            copy.id = app.project.alloc_id();
            copy.x = (copy.x + 0.1).min(1.0);
            let id = copy.id;
            app.project.overlays.push(copy);
            app.focus = Focus::Overlay(id);
        }
        if ui.button(egui::RichText::new("삭제").color(theme::DANGER)).clicked() {
            app.project.overlays.remove(i);
            app.focus = Focus::Project;
        }
    });
}

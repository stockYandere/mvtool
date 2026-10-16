//! Lyrics without an SRT file: paste the words, then play the music and press
//! Enter whenever the next line starts.

use eframe::egui::{self, Key, RichText};
use mv_core::{Lyric, MIN_SCENE_MS, lyric_lines, lyrics_from_taps};

use crate::app::MvApp;
use crate::theme;

pub struct LyricTool {
    text: String,
    recording: bool,
    from_start: bool,
    lines: Vec<String>,
    taps: Vec<u64>,
}

impl LyricTool {
    pub fn recording(&self) -> bool {
        self.recording
    }
}

pub fn open(app: &mut MvApp) {
    let text = app.project.lyrics.iter().map(|l| l.text.replace('\n', " ")).collect::<Vec<_>>().join("\n");
    app.lyric_tool = Some(LyricTool { text, recording: false, from_start: true, lines: Vec::new(), taps: Vec::new() });
}

/// Handles tapping keys before the editor's own shortcuts see them.
pub fn keys(app: &mut MvApp, ctx: &egui::Context) {
    if !app.lyric_tool.as_ref().is_some_and(|t| t.recording) {
        return;
    }
    let pressed = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
    if pressed(Key::Enter) || pressed(Key::ArrowDown) {
        tap(app);
    }
    if pressed(Key::Backspace) {
        let tool = app.lyric_tool.as_mut().unwrap();
        tool.taps.pop();
    }
    if pressed(Key::Escape) {
        finish(app, None);
    }
}

fn tap(app: &mut MvApp) {
    let now = app.playhead;
    let tool = app.lyric_tool.as_mut().unwrap();
    if tool.taps.len() < tool.lines.len() {
        tool.taps.push(now);
    } else {
        // One more tap after the last line marks where it ends.
        finish(app, Some(now));
    }
}

fn finish(app: &mut MvApp, last_end: Option<u64>) {
    app.playback.stop();
    let Some(tool) = app.lyric_tool.as_mut() else { return };
    tool.recording = false;
    if tool.taps.is_empty() {
        return;
    }
    let last = tool.taps.last().copied().unwrap_or(0);
    let last_len = last_end.map_or(3000, |e| e.saturating_sub(last).max(MIN_SCENE_MS));
    let lyrics = lyrics_from_taps(&tool.lines, &tool.taps, last_len);
    let n = lyrics.len();
    app.project.lyrics = lyrics;
    app.lyric_tool = None;
    app.set_status(format!("가사 {n}줄의 시간을 맞췄습니다 · 아래 [가사에 맞추기]로 사진도 맞출 수 있습니다"));
}

/// Spreads the lines evenly over the music (or the video).
fn spread(app: &mut MvApp, lines: &[String]) {
    let total = app.project.audio_range().map(|r| r.1).filter(|e| *e > 0).unwrap_or(app.project.total_ms()).max(lines.len() as u64 * 1000);
    let n = lines.len() as u64;
    app.project.lyrics = lines
        .iter()
        .enumerate()
        .map(|(i, text)| Lyric { start_ms: total * i as u64 / n, end_ms: total * (i as u64 + 1) / n, text: text.clone() })
        .collect();
    app.lyric_tool = None;
    app.set_status(format!("가사 {n}줄을 고르게 배치했습니다 · 타임라인에서 끌어 조정할 수 있습니다"));
}

pub fn show(app: &mut MvApp, ctx: &egui::Context) {
    let Some(tool) = app.lyric_tool.as_mut() else { return };
    let mut open = true;
    let mut action = None;
    egui::Window::new("가사 입력")
        .open(&mut open)
        .collapsible(false)
        .default_width(440.0)
        .pivot(egui::Align2::CENTER_TOP)
        .default_pos(ctx.content_rect().center_top() + egui::vec2(0.0, 90.0))
        .show(ctx, |ui| {
            if !tool.recording {
                ui.label("가사를 한 줄씩 붙여 넣으세요. 빈 줄은 무시합니다.");
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(&mut tool.text).desired_rows(12).desired_width(f32::INFINITY));
                });
                let n = lyric_lines(&tool.text).len();
                ui.label(RichText::new(format!("{n}줄")).color(theme::MUTED));
                ui.checkbox(&mut tool.from_start, "처음부터 재생");
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(n > 0, theme::primary("▶ 들으면서 Enter로 시간 맞추기"))
                        .on_hover_text("음악이 재생되면 각 줄이 시작될 때 Enter(또는 ↓)를 누르세요")
                        .clicked()
                    {
                        action = Some("record");
                    }
                    if ui.add_enabled(n > 0, egui::Button::new("고르게 배치")).on_hover_text("시간을 똑같이 나눠 넣습니다").clicked()
                    {
                        action = Some("spread");
                    }
                });
            } else {
                let done = tool.taps.len();
                let total = tool.lines.len();
                ui.label(RichText::new(format!("{done} / {total}줄")).color(theme::MUTED));
                if done > 0 {
                    ui.label(RichText::new(&tool.lines[done - 1]).color(theme::MUTED));
                }
                let next = tool.lines.get(done).map_or("(마지막 줄이 끝나는 곳에서 한 번 더)", String::as_str);
                ui.label(RichText::new(format!("다음 ▶ {next}")).size(20.0).strong().color(theme::ACCENT));
                ui.add_space(6.0);
                ui.label("Enter / ↓ : 다음 줄 시작 · Backspace : 한 줄 취소 · Esc : 여기까지 저장");
                ui.horizontal(|ui| {
                    if ui.add(theme::primary("탭")).clicked() {
                        action = Some("tap");
                    }
                    if ui.button("한 줄 취소").clicked() {
                        tool.taps.pop();
                    }
                    if ui.button("여기까지 저장").clicked() {
                        action = Some("finish");
                    }
                });
            }
        });
    match action {
        Some("record") => {
            let tool = app.lyric_tool.as_mut().unwrap();
            tool.lines = lyric_lines(&tool.text);
            tool.taps.clear();
            tool.recording = true;
            let from = if tool.from_start { 0 } else { app.playhead };
            app.playback.stop();
            app.playhead = from;
            app.start_playback();
        }
        Some("spread") => {
            let lines = lyric_lines(&app.lyric_tool.as_ref().unwrap().text);
            spread(app, &lines);
        }
        Some("tap") => tap(app),
        Some("finish") => finish(app, None),
        _ => {}
    }
    if !open {
        app.playback.stop();
        app.lyric_tool = None;
    }
}

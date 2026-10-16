//! Editor state and the per-frame loop.
//!
//! Undo works by diffing: each frame starts from a snapshot of the project, and
//! whatever any panel changed becomes one undo step once the mouse is released
//! and no text field is being typed in. Panels can therefore edit `project`
//! directly without any bookkeeping.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};
use mv_core::{History, MediaKind, Project, SceneId, Template, natural_cmp, srt};

use crate::assets::Assets;
use crate::export_job::ExportJob;
use crate::playback::Playback;
use crate::preview::PreviewState;
use crate::timeline::TimelineState;
use crate::{bin, inspector, preview, theme, timeline};

/// `(display name, file)` of fonts that can draw Hangul; `None` while scanning.
pub type FontList = std::sync::Arc<std::sync::Mutex<Option<Vec<(String, PathBuf)>>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Project,
    Scenes,
    Music,
    Lyric(usize),
    Overlay(u32),
}

/// Things that replace the project or walk history; run at the start of the
/// next frame, before the undo snapshot is taken.
pub enum Action {
    Undo,
    Redo,
    New(u32, u32),
    Open(PathBuf),
    Recover(PathBuf),
    Save,
    SaveAs,
}

enum Dialog {
    NewProject,
    Message(String, String),
    Missing(Vec<PathBuf>),
    Export,
    Unsaved(Box<Action>),
    UnsavedClose,
}

pub struct MvApp {
    pub project: Project,
    history: History,
    pending_undo: Option<Project>,
    /// Bumped whenever the project changes, so cached renders know to refresh.
    pub revision: u64,
    path: Option<PathBuf>,
    dirty: bool,
    pub assets: Assets,
    pub playback: Playback,
    pub playhead: u64,
    pub selected: Vec<SceneId>,
    pub focus: Focus,
    pub cell: usize,
    pub bin_selection: Vec<mv_core::MediaId>,
    pub tl: TimelineState,
    pub preview: PreviewState,
    pub beats_per_scene: u32,
    pub regroup_template: Template,
    pub lyric_tool: Option<crate::lyrics_tool::LyricTool>,
    /// Korean-capable system fonts, filled in by a background scan.
    pub fonts: FontList,
    recent: Vec<PathBuf>,
    export_quality: mv_export::ExportQuality,
    export_srt: bool,
    export: Option<ExportJob>,
    status: (String, Instant),
    actions: Vec<Action>,
    dialog: Option<Dialog>,
    last_autosave: Instant,
    recover: Option<PathBuf>,
    allow_close: bool,
}

fn data_file(name: &str) -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", "MVTool")?;
    std::fs::create_dir_all(dirs.data_dir()).ok()?;
    Some(dirs.data_dir().join(name))
}

fn autosave_path() -> Option<PathBuf> {
    data_file("autosave.mvproj")
}

fn load_recent() -> Vec<PathBuf> {
    data_file("recent.json").and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

impl MvApp {
    pub fn new(_cc: &eframe::CreationContext, open: Vec<PathBuf>) -> Self {
        let recover = autosave_path().filter(|p| p.exists());
        let mut app = MvApp {
            project: Project::default(),
            history: History::default(),
            pending_undo: None,
            revision: 0,
            path: None,
            dirty: false,
            assets: Assets::new(),
            playback: Playback::new(),
            playhead: 0,
            selected: Vec::new(),
            focus: Focus::Project,
            cell: 0,
            bin_selection: Vec::new(),
            tl: TimelineState::default(),
            preview: PreviewState::default(),
            beats_per_scene: 4,
            regroup_template: Template::Grid4,
            lyric_tool: None,
            fonts: Default::default(),
            recent: load_recent(),
            export_quality: mv_export::ExportQuality::Standard,
            export_srt: false,
            export: None,
            status: (String::new(), Instant::now()),
            actions: Vec::new(),
            dialog: None,
            last_autosave: Instant::now(),
            recover,
            allow_close: false,
        };
        match open.as_slice() {
            [p] if p.extension().is_some_and(|e| e == mv_core::io::EXTENSION) => app.actions.push(Action::Open(p.clone())),
            [] if app.recover.is_none() => app.dialog = Some(Dialog::NewProject),
            [] => {}
            files => app.import_paths(files.to_vec()),
        }
        let fonts = app.fonts.clone();
        std::thread::spawn(move || *fonts.lock().unwrap() = Some(mv_render::korean_system_fonts()));
        if app.assets.ffmpeg.is_none() {
            app.set_status("ffmpeg를 찾지 못했습니다. 음악 불러오기와 MP4 출력에 필요합니다 (README 참고).");
        }
        app
    }

    pub fn set_status(&mut self, text: impl Into<String>) {
        self.status = (text.into(), Instant::now());
    }

    pub fn act(&mut self, action: Action) {
        self.actions.push(action);
    }

    pub fn can_undo(&self) -> bool {
        self.pending_undo.is_some() || self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    // ----- selection helpers -------------------------------------------------

    pub fn selected_indices(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.selected.iter().filter_map(|id| self.project.scene_index(*id)).collect();
        v.sort_unstable();
        v
    }

    /// The scene the inspector edits: the last one clicked.
    pub fn primary(&self) -> Option<usize> {
        self.selected.last().and_then(|id| self.project.scene_index(*id))
    }

    pub fn select_scene(&mut self, index: usize, add: bool, range: bool) {
        let Some(id) = self.project.scenes.get(index).map(|s| s.id) else { return };
        if range && let Some(anchor) = self.primary() {
            let (a, b) = (anchor.min(index), anchor.max(index));
            for s in &self.project.scenes[a..=b] {
                if !self.selected.contains(&s.id) {
                    self.selected.push(s.id);
                }
            }
            self.selected.retain(|x| *x != id);
            self.selected.push(id);
        } else if add {
            if let Some(pos) = self.selected.iter().position(|x| *x == id) {
                self.selected.remove(pos);
            } else {
                self.selected.push(id);
            }
        } else {
            self.selected = vec![id];
        }
        self.focus = if self.selected.is_empty() { Focus::Project } else { Focus::Scenes };
        self.cell = 0;
        // Show the selected scene in the preview.
        let start = self.project.scene_start_ms(index);
        let end = start + self.project.scenes[index].duration_ms;
        if !(start..end).contains(&self.playhead) {
            self.seek(start + (end - start).min(400) / 2);
        }
    }

    pub fn seek(&mut self, ms: u64) {
        let ms = ms.min(self.timeline_end());
        self.playhead = ms;
        if self.playback.is_playing() {
            self.start_playback();
        }
    }

    /// End of everything on the timeline (video, music, lyrics, overlays).
    pub fn timeline_end(&self) -> u64 {
        let p = &self.project;
        p.total_ms()
            .max(p.audio_range().map_or(0, |r| r.1))
            .max(p.lyrics.iter().map(|l| l.end_ms).max().unwrap_or(0))
            .max(p.overlays.iter().map(|o| o.end_ms).max().unwrap_or(0))
    }

    /// Puts pictures over the scenes as overlays (characters, stickers) from `at_ms`,
    /// lasting until the end of the scene there (at least 2 s).
    pub fn add_overlays(&mut self, ids: &[mv_core::MediaId], at_ms: u64) {
        let until = match self.project.scene_at(at_ms) {
            Some((i, _)) if at_ms < self.project.total_ms() => self.project.scene_start_ms(i) + self.project.scenes[i].duration_ms,
            _ => at_ms + 4000,
        };
        let mut last = None;
        for &id in ids {
            last = Some(self.project.add_overlay(id, at_ms, until.saturating_sub(at_ms).max(2000)));
        }
        if let Some(id) = last {
            self.focus = Focus::Overlay(id);
            // Step past the fade-in so the new overlay is visible in the preview.
            self.seek(at_ms + 300);
            self.set_status(format!("요소 {}개를 올렸습니다 · 미리보기에서 끌어 옮기고, 휠로 크기 조절", ids.len()));
        }
    }

    /// Adds a text title at the playhead, lasting until the end of that scene.
    pub fn add_text(&mut self) {
        let at = self.playhead;
        let until = match self.project.scene_at(at) {
            Some((i, _)) if at < self.project.total_ms() => self.project.scene_start_ms(i) + self.project.scenes[i].duration_ms,
            _ => at + 4000,
        };
        let id = self.project.add_text_overlay("제목을 입력하세요", at, until.saturating_sub(at).max(2000));
        self.focus = Focus::Overlay(id);
        self.seek(at + 400);
        self.set_status("글자를 올렸습니다 · 오른쪽에서 내용을 바꾸고, 미리보기에서 끌어 옮기세요");
    }

    /// Points missing media at files with the same name found under `dir`.
    fn relink(&mut self, dir: &Path) -> usize {
        let mut found = std::collections::HashMap::new();
        index_files(dir, &mut found, 0);
        let mut fixed = 0;
        for m in &mut self.project.media {
            if !Path::new(&m.path).exists()
                && let Some(p) = Path::new(&m.path).file_name().and_then(|n| found.get(n))
            {
                m.path = abs(p);
                self.assets.forget(m.id);
                fixed += 1;
            }
        }
        fixed
    }

    pub fn start_playback(&mut self) {
        let audio = self.project.audio.as_ref().and_then(|a| self.assets.audio.get(&a.media)).cloned();
        if self.playhead >= self.timeline_end().saturating_sub(10) {
            self.playhead = 0;
        }
        self.playback.play(&self.project, audio.as_ref(), self.playhead);
    }

    pub fn toggle_play(&mut self) {
        if self.playback.is_playing() {
            self.playback.stop();
        } else {
            self.start_playback();
        }
    }

    pub fn delete_selected(&mut self) {
        if let Focus::Overlay(id) = self.focus {
            self.project.overlays.retain(|o| o.id != id);
            self.focus = Focus::Project;
            self.set_status("요소를 지웠습니다 · Ctrl+Z로 되돌리기");
            return;
        }
        let idx = self.selected_indices();
        if idx.is_empty() {
            return;
        }
        self.project.remove_scenes(&idx);
        self.selected.clear();
        self.focus = Focus::Project;
        self.set_status(format!("장면 {}개 삭제 · Ctrl+Z로 되돌리기", idx.len()));
    }

    // ----- importing ---------------------------------------------------------

    pub fn pick_files(&mut self) {
        let files = rfd::FileDialog::new()
            .add_filter(
                "사진·음악·가사",
                &[
                    "png", "jpg", "jpeg", "webp", "gif", "bmp", "heic", "heif", "avif", "tif", "tiff", "mp3", "wav", "flac", "m4a", "aac",
                    "ogg", "opus", "srt", "vtt",
                ],
            )
            .pick_files();
        if let Some(files) = files {
            self.import_paths(files);
        }
    }

    pub fn pick_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.import_paths(vec![dir]);
        }
    }

    pub fn import_paths(&mut self, paths: Vec<PathBuf>) {
        let mut images = Vec::new();
        let mut others = Vec::new();
        for p in paths {
            if p.is_dir() {
                let mut found = Vec::new();
                collect_images(&p, &mut found);
                found.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
                images.extend(found);
            } else if mv_media::is_image_file(&p) {
                images.push(p);
            } else {
                others.push(p);
            }
        }
        images.sort_by(|a, b| natural_cmp(&name_of(a), &name_of(b)));
        let mut notes = Vec::new();

        if !images.is_empty() {
            let ids: Vec<_> = images.iter().map(|p| self.project.add_media(&name_of(p), &abs(p), MediaKind::Image, None)).collect();
            if self.project.scenes.is_empty() {
                let range = self.project.insert_images(0, &ids, Template::Single);
                self.selected = vec![self.project.scenes[range.start].id];
                self.focus = Focus::Scenes;
                notes.push(format!("사진 {}장을 타임라인에 넣었습니다", ids.len()));
            } else {
                self.bin_selection = ids.clone();
                notes.push(format!("사진 {}장을 미디어에 추가 · 타임라인이나 미리보기로 끌어 넣으세요", ids.len()));
            }
        }
        for p in others {
            if mv_media::is_audio_file(&p) {
                let id = self.project.add_media(&name_of(&p), &abs(&p), MediaKind::Audio, None);
                if let Some(old) = self.project.audio.as_ref().map(|a| a.media).filter(|o| *o != id) {
                    self.project.media.retain(|m| m.id != old);
                }
                self.project.set_audio(id);
                self.sync_durations();
                notes.push(format!("음악: {}", name_of(&p)));
            } else if mv_media::is_lyrics_file(&p) {
                match mv_media::read_text_file(&p).map_err(|e| e.to_string()).and_then(|t| srt::parse_srt(&t).map_err(|e| e.to_string())) {
                    Ok(cues) => {
                        notes.push(format!("가사 {}줄 · [가사에 맞추기]로 장면을 맞출 수 있습니다", cues.len()));
                        self.project.lyrics = cues;
                    }
                    Err(e) => notes.push(format!("가사 오류: {e}")),
                }
            } else {
                notes.push(format!("지원하지 않는 파일: {}", name_of(&p)));
            }
        }
        if !notes.is_empty() {
            self.set_status(notes.join(" · "));
        }
    }

    /// Copies known music durations into the project (they are not part of undo).
    fn sync_durations(&mut self) -> bool {
        let mut changed = false;
        for m in &mut self.project.media {
            if let Some(a) = self.assets.audio.get(&m.id) {
                let d = Some(a.duration_ms());
                if m.duration_ms != d {
                    m.duration_ms = d;
                    changed = true;
                }
            }
        }
        changed
    }

    // ----- files -------------------------------------------------------------

    fn replace_project(&mut self, project: Project, path: Option<PathBuf>) {
        self.playback.stop();
        self.project = project;
        self.path = path;
        self.history.clear();
        self.pending_undo = None;
        self.dirty = false;
        self.selected.clear();
        self.bin_selection.clear();
        self.focus = Focus::Project;
        self.playhead = 0;
        self.revision += 1;
        self.sync_durations();
    }

    fn save_to(&mut self, path: PathBuf) {
        match mv_core::io::save(&self.project, &path) {
            Ok(()) => {
                self.set_status(format!("저장했습니다: {}", path.display()));
                self.remember(&path);
                self.path = Some(path);
                self.dirty = false;
                if let Some(a) = autosave_path() {
                    std::fs::remove_file(a).ok();
                }
            }
            Err(e) => self.dialog = Some(Dialog::Message("저장하지 못했습니다".into(), e.to_string())),
        }
    }

    fn run_actions(&mut self) {
        for action in std::mem::take(&mut self.actions) {
            let replaces = matches!(action, Action::New(..) | Action::Open(_) | Action::Recover(_));
            if replaces && self.dirty {
                self.dialog = Some(Dialog::Unsaved(Box::new(action)));
                continue;
            }
            self.run_action(action);
        }
    }

    fn run_action(&mut self, action: Action) {
        match action {
            Action::Undo | Action::Redo => {
                self.playback.stop();
                if let Some(before) = self.pending_undo.take() {
                    self.history.push(before);
                }
                let ok = if matches!(action, Action::Undo) {
                    self.history.undo(&mut self.project)
                } else {
                    self.history.redo(&mut self.project)
                };
                if ok {
                    self.sync_durations();
                    self.dirty = true;
                    self.revision += 1;
                    self.selected.retain(|id| self.project.scene_index(*id).is_some());
                }
            }
            Action::New(w, h) => {
                let mut p = Project::new(w, h);
                p.settings.fps = 30;
                self.replace_project(p, None);
                self.set_status("새 프로젝트 · 사진·음악·가사 파일을 끌어다 놓으세요");
            }
            Action::Open(path) => match mv_core::io::load(&path) {
                Ok(p) => {
                    let missing = mv_core::io::missing_media(&p);
                    self.remember(&path);
                    self.replace_project(p, Some(path.clone()));
                    if missing.is_empty() {
                        self.set_status(format!("열었습니다: {}", path.display()));
                    } else {
                        self.dialog = Some(Dialog::Missing(missing));
                    }
                }
                Err(e) => self.dialog = Some(Dialog::Message("열지 못했습니다".into(), e.to_string())),
            },
            Action::Recover(path) => {
                if let Ok(p) = mv_core::io::load(&path) {
                    self.replace_project(p, None);
                    self.dirty = true;
                    self.set_status("자동 저장본을 복구했습니다. 저장해 두세요.");
                }
                self.recover = None;
            }
            Action::Save => match self.path.clone() {
                Some(p) => self.save_to(p),
                None => self.run_action(Action::SaveAs),
            },
            Action::SaveAs => {
                let file = rfd::FileDialog::new()
                    .add_filter("MV Tool 프로젝트", &[mv_core::io::EXTENSION])
                    .set_file_name("나의 MV.mvproj")
                    .save_file();
                if let Some(mut p) = file {
                    if p.extension().is_none() {
                        p.set_extension(mv_core::io::EXTENSION);
                    }
                    self.save_to(p);
                }
            }
        }
    }

    /// Puts a project at the top of the recent list.
    fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(8);
        if let Some(file) = data_file("recent.json") {
            std::fs::write(file, serde_json::to_string(&self.recent).unwrap_or_default()).ok();
        }
    }

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("MV Tool 프로젝트", &[mv_core::io::EXTENSION]).pick_file() {
            self.act(Action::Open(p));
        }
    }

    fn start_export(&mut self) {
        if self.project.scenes.is_empty() {
            self.dialog = Some(Dialog::Message("출력할 장면이 없습니다".into(), "사진을 먼저 넣어 주세요.".into()));
        } else {
            self.dialog = Some(Dialog::Export);
        }
    }

    fn choose_export_file(&mut self) {
        if self.project.scenes.is_empty() {
            self.dialog = Some(Dialog::Message("출력할 장면이 없습니다".into(), "사진을 먼저 넣어 주세요.".into()));
            return;
        }
        let Some(ffmpeg) = self.assets.ffmpeg.clone() else {
            self.dialog = Some(Dialog::Message("ffmpeg가 필요합니다".into(), mv_media::MediaError::FfmpegMissing.to_string()));
            return;
        };
        let name =
            self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "나의 MV".into());
        if let Some(mut out) = rfd::FileDialog::new().add_filter("MP4 동영상", &["mp4"]).set_file_name(format!("{name}.mp4")).save_file()
        {
            if out.extension().is_none() {
                out.set_extension("mp4");
            }
            self.playback.stop();
            self.export = Some(ExportJob::start(self.project.clone(), out, ffmpeg, self.export_quality));
        }
    }

    // ----- frame -------------------------------------------------------------

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = Modifiers::COMMAND;
        let pressed = |ctx: &egui::Context, m, k| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        if pressed(ctx, cmd | Modifiers::SHIFT, Key::Z) || pressed(ctx, cmd, Key::Y) {
            self.act(Action::Redo);
        }
        if pressed(ctx, cmd, Key::Z) {
            self.act(Action::Undo);
        }
        if pressed(ctx, cmd | Modifiers::SHIFT, Key::S) {
            self.act(Action::SaveAs);
        }
        if pressed(ctx, cmd, Key::S) {
            self.act(Action::Save);
        }
        if pressed(ctx, cmd, Key::O) {
            self.open_dialog();
        }
        if pressed(ctx, cmd, Key::I) {
            self.pick_files();
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if pressed(ctx, Modifiers::NONE, Key::Space) {
            self.toggle_play();
        }
        if pressed(ctx, Modifiers::NONE, Key::Delete) || pressed(ctx, Modifiers::NONE, Key::Backspace) {
            self.delete_selected();
        }
        if pressed(ctx, cmd, Key::D)
            && let Some(i) = self.primary()
            && let Some(new) = self.project.duplicate_scene(i)
        {
            self.selected = vec![self.project.scenes[new].id];
        }
        if pressed(ctx, Modifiers::NONE, Key::S) && self.project.split_at(self.playhead).is_some() {
            self.set_status("재생 위치에서 장면을 나눴습니다");
        }
        if pressed(ctx, cmd, Key::A) {
            self.selected = self.project.scenes.iter().map(|s| s.id).collect();
            self.focus = Focus::Scenes;
        }
        if pressed(ctx, Modifiers::NONE, Key::Escape) {
            self.selected.clear();
            self.focus = Focus::Project;
        }
        if pressed(ctx, Modifiers::NONE, Key::Home) {
            self.seek(0);
        }
        // Up/down: previous/next scene boundary.
        let mut bounds: Vec<u64> = (0..=self.project.scenes.len()).map(|i| self.project.scene_start_ms(i)).collect();
        bounds.dedup();
        if pressed(ctx, Modifiers::NONE, Key::ArrowUp)
            && let Some(t) = bounds.iter().rev().find(|t| **t + 50 < self.playhead)
        {
            self.seek(*t);
        }
        if pressed(ctx, Modifiers::NONE, Key::ArrowDown)
            && let Some(t) = bounds.iter().find(|t| **t > self.playhead + 50)
        {
            self.seek(*t);
        }
        let step = 1000 / self.project.settings.fps.max(1) as u64;
        if pressed(ctx, Modifiers::NONE, Key::ArrowLeft) {
            self.seek(self.playhead.saturating_sub(step));
        }
        if pressed(ctx, Modifiers::NONE, Key::ArrowRight) {
            self.seek(self.playhead + step);
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("MV Tool").size(18.0).strong().color(theme::ACCENT));
            ui.separator();
            if ui.button("새로 만들기").clicked() {
                self.dialog = Some(Dialog::NewProject);
            }
            if ui.button("열기").on_hover_text("Ctrl+O").clicked() {
                self.open_dialog();
            }
            if ui.button("저장").on_hover_text("Ctrl+S").clicked() {
                self.act(Action::Save);
            }
            ui.separator();
            if ui.add_enabled(self.can_undo(), egui::Button::new("되돌리기")).on_hover_text("Ctrl+Z").clicked() {
                self.act(Action::Undo);
            }
            if ui.add_enabled(self.can_redo(), egui::Button::new("다시")).on_hover_text("Ctrl+Y").clicked() {
                self.act(Action::Redo);
            }
            ui.separator();
            let s = &self.project.settings;
            ui.label(egui::RichText::new(format!("{} × {} · {}fps", s.width, s.height, s.fps)).color(theme::MUTED));
            if let Some(path) = self.recover.clone() {
                ui.separator();
                ui.label(egui::RichText::new("저장하지 않은 이전 작업이 있습니다").color(theme::ACCENT));
                if ui.button("복구").clicked() {
                    self.act(Action::Recover(path));
                }
                if ui.button("무시").clicked() {
                    self.recover = None;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(theme::primary("MP4 내보내기")).clicked() {
                    self.start_export();
                }
                let title = self
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "새 프로젝트".into());
                ui.label(egui::RichText::new(format!("{title}{}", if self.dirty { " •" } else { "" })).color(theme::MUTED));
            });
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.take() else { return };
        let mut keep = true;
        let modal = egui::Modal::new(egui::Id::new("dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            match &dialog {
                Dialog::NewProject => {
                    ui.heading("새 프로젝트");
                    ui.label("영상 비율을 고르세요. 나중에 오른쪽 '프로젝트'에서 바꿀 수 있습니다.");
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for &(name, w, h) in mv_core::ASPECT_PRESETS {
                            if ui.add_sized([120.0, 56.0], egui::Button::new(format!("{name}\n{w}×{h}"))).clicked() {
                                self.actions.push(Action::New(w, h));
                                keep = false;
                            }
                        }
                    });
                    let recent: Vec<PathBuf> = self.recent.iter().filter(|p| p.exists()).cloned().collect();
                    if !recent.is_empty() {
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new("최근 프로젝트").strong().color(theme::ACCENT));
                        for p in recent {
                            let name = name_of(&p);
                            if ui.button(&name).on_hover_text(p.display().to_string()).clicked() {
                                self.actions.push(Action::Open(p));
                                keep = false;
                            }
                        }
                    }
                    ui.add_space(8.0);
                    if ui.button("닫기").clicked() {
                        keep = false;
                    }
                }
                Dialog::Missing(files) => {
                    ui.heading("찾을 수 없는 파일");
                    ui.label("옮겨졌거나 이름이 바뀐 파일이 있습니다. 파일이 있는 폴더를 고르면 같은 이름의 파일을 찾아 다시 연결합니다.");
                    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        for f in files {
                            ui.label(egui::RichText::new(f.display().to_string()).small().color(theme::MUTED));
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary("폴더에서 찾기")).clicked()
                            && let Some(dir) = rfd::FileDialog::new().pick_folder()
                        {
                            let fixed = self.relink(&dir);
                            let left = mv_core::io::missing_media(&self.project).len();
                            self.set_status(format!(
                                "{fixed}개를 다시 연결했습니다{}",
                                if left > 0 { format!(" · 아직 {left}개 없음") } else { String::new() }
                            ));
                            keep = left > 0;
                        }
                        if ui.button("닫기").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Export => {
                    ui.heading("MP4 내보내기");
                    let s = &self.project.settings;
                    ui.label(format!("{} × {} · {}fps · {}", s.width, s.height, s.fps, srt::format_time(self.project.total_ms())));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("화질");
                        for q in mv_export::ExportQuality::ALL {
                            ui.selectable_value(&mut self.export_quality, q, q.label());
                        }
                    });
                    if !self.project.lyrics.is_empty() {
                        ui.checkbox(&mut self.export_srt, "가사 SRT 파일도 함께 저장 (유튜브 자막용)");
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary("저장할 위치 고르기")).clicked() {
                            keep = false;
                            self.choose_export_file();
                        }
                        if ui.button("취소").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Message(title, body) => {
                    ui.heading(title);
                    ui.add(egui::Label::new(body).wrap());
                    if ui.button("확인").clicked() {
                        keep = false;
                    }
                }
                Dialog::Unsaved(_) | Dialog::UnsavedClose => {
                    ui.heading("저장하지 않은 변경 사항");
                    ui.label("지금 작업을 저장할까요?");
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary("저장")).clicked() {
                            self.run_action(Action::Save);
                            keep = self.dirty; // stays open if saving was cancelled
                        }
                        if ui.button("저장 안 함").clicked() {
                            self.dirty = false;
                            keep = false;
                        }
                        if ui.button("취소").clicked() {
                            keep = false;
                        }
                    });
                }
            }
        });
        if modal.should_close() && !matches!(dialog, Dialog::NewProject) {
            keep = false;
        }
        if keep {
            self.dialog.get_or_insert(dialog);
        } else if !self.dirty {
            // Continue whatever was waiting on the unsaved-changes question.
            match dialog {
                Dialog::Unsaved(action) => self.actions.push(*action),
                Dialog::UnsavedClose => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
    }

    fn autosave(&mut self) {
        if self.dirty && self.last_autosave.elapsed() > Duration::from_secs(30) {
            self.last_autosave = Instant::now();
            if let Some(path) = autosave_path() {
                mv_core::io::save(&self.project, &path).ok();
            }
        }
    }
}

impl eframe::App for MvApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        let loaded = self.assets.update(&ctx, &self.project);
        if loaded.changed {
            self.revision += 1;
        }
        if !loaded.durations.is_empty() && self.sync_durations() {
            self.revision += 1;
        }
        if !loaded.errors.is_empty() {
            self.set_status(format!("열 수 없는 파일: {}", loaded.errors.join(" / ")));
        }
        self.run_actions();
        let around = self.project.media_between(self.playhead.saturating_sub(3000), self.playhead + 8000);
        self.assets.keep_preview(&ctx, &self.project, &around);
        if let Some(pos) = self.playback.position() {
            self.playhead = pos;
            // Play to the end of the video, or of the music while timing lyrics.
            let tapping = self.lyric_tool.as_ref().is_some_and(|t| t.recording());
            let end = if tapping || self.project.scenes.is_empty() { self.timeline_end() } else { self.project.total_ms() };
            if pos >= end {
                self.playback.stop();
                self.playhead = end;
            }
            ctx.request_repaint();
        }

        let snapshot = self.project.clone();

        let dropped: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            if matches!(self.dialog, Some(Dialog::NewProject)) {
                self.dialog = None;
            }
            self.import_paths(dropped);
        }
        crate::lyrics_tool::keys(self, &ctx);
        self.shortcuts(&ctx);

        egui::Panel::top("top").frame(egui::Frame::side_top_panel(ui.style()).inner_margin(8.0)).show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status").exact_size(26.0).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let fresh = self.status.1.elapsed() < Duration::from_secs(8);
                ui.label(egui::RichText::new(&self.status.0).color(if fresh { egui::Color32::WHITE } else { theme::MUTED }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("Space 재생 · S 나누기 · Del 삭제 · Ctrl+D 복제 · Ctrl+Z 되돌리기").color(theme::MUTED));
                });
            });
        });
        egui::Panel::bottom("timeline").resizable(true).default_size(250.0).min_size(180.0).show(ui, |ui| timeline::show(self, ui));
        egui::Panel::left("bin").resizable(true).default_size(250.0).min_size(180.0).show(ui, |ui| bin::show(self, ui));
        egui::Panel::right("inspector").resizable(true).default_size(300.0).min_size(240.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| inspector::show(self, ui));
        });
        egui::CentralPanel::default().show(ui, |ui| preview::show(self, ui));

        crate::lyrics_tool::show(self, &ctx);
        bin::paint_drag_preview(self, &ctx);
        self.dialogs(&ctx);
        if let Some(job) = &mut self.export
            && let Some(result) = job.show(&ctx)
        {
            let srt_path = job.output().with_extension("srt");
            let msg = match result {
                Ok(mut text) => {
                    if self.export_srt && !self.project.lyrics.is_empty() {
                        match std::fs::write(&srt_path, srt::write_srt(&self.project.lyrics)) {
                            Ok(()) => text += &format!("\n가사: {}", srt_path.display()),
                            Err(e) => text += &format!("\n가사 저장 실패: {e}"),
                        }
                    }
                    ("내보내기 완료".to_string(), text)
                }
                Err(text) => ("내보내기 실패".to_string(), text),
            };
            self.export = None;
            self.dialog = Some(Dialog::Message(msg.0, msg.1));
        }

        if self.project != snapshot {
            self.pending_undo.get_or_insert(snapshot);
            self.dirty = true;
            self.revision += 1;
        }
        let interacting = ctx.input(|i| i.pointer.any_down()) || ctx.egui_wants_keyboard_input();
        if !interacting && let Some(before) = self.pending_undo.take() {
            self.history.push(before);
        }
        self.autosave();

        if ctx.input(|i| i.viewport().close_requested()) && self.dirty && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::UnsavedClose);
        }
        if self.lyric_tool.as_ref().is_some_and(|t| t.recording()) {
            ctx.request_repaint();
        }
        if self.assets.is_loading() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn on_exit(&mut self) {
        if !self.dirty
            && let Some(a) = autosave_path()
        {
            std::fs::remove_file(a).ok();
        }
    }
}

fn index_files(dir: &Path, out: &mut std::collections::HashMap<std::ffi::OsString, PathBuf>, depth: u32) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 6 {
                index_files(&p, out, depth + 1);
            }
        } else if let Some(name) = p.file_name() {
            out.entry(name.to_os_string()).or_insert(p);
        }
    }
}

fn collect_images(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_images(&p, out);
        } else if mv_media::is_image_file(&p) {
            out.push(p);
        }
    }
}

pub fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn abs(p: &Path) -> String {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().into_owned()
}

//! The editing session behind the app: the project, its undo history, decoded
//! music and the preview renderer. The app talks to it in JSON commands.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use mv_core::{History, MediaKind, Project, Template, srt};
use mv_media::AudioData;
use mv_render::{ImageCache, Quality, Renderer};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tiny_skia::Pixmap;

use crate::audio;

/// Longest side preview pictures are kept at.
const PREVIEW_SIDE: u32 = 1080;
/// Pictures used this far around the previewed time stay loaded.
const PREVIEW_WINDOW_MS: u64 = 6_000;

/// Decoded music of the project's audio track.
pub struct Song {
    pub path: String,
    pub data: AudioData,
}

#[derive(Default)]
struct State {
    project: Arc<Project>,
    history: History,
    song: Option<Arc<Song>>,
}

pub struct Engine {
    state: Mutex<State>,
    renderer: Renderer,
    preview: ImageCache,
}

type Reply = Result<Value, String>;

fn arg<T: DeserializeOwned>(cmd: &Value, key: &str) -> Result<T, String> {
    let v = cmd.get(key).cloned().unwrap_or(Value::Null);
    serde_json::from_value(v).map_err(|e| format!("'{key}': {e}"))
}

fn opt<T: DeserializeOwned>(cmd: &Value, key: &str) -> Option<T> {
    cmd.get(key).cloned().and_then(|v| serde_json::from_value(v).ok())
}

/// Automatic zoom/pan and crossfades on (for every scene and new photos), or a
/// clean look: still pictures and hard cuts.
fn set_auto_effects(p: &mut Project, on: bool) {
    use mv_core::{Motion, Transition, TransitionKind};
    let motion = if on { Motion::Auto } else { Motion::None };
    let transition = Transition { kind: if on { TransitionKind::Crossfade } else { TransitionKind::None }, duration_ms: 400 };
    p.settings.default_motion = motion;
    p.settings.default_transition = transition;
    for s in &mut p.scenes {
        s.transition = transition;
        for c in &mut s.cells {
            c.motion = motion;
        }
    }
}

/// `media`: one photo id or a list of them.
fn media_list(cmd: &Value) -> Result<Vec<u32>, String> {
    match cmd.get("media") {
        Some(Value::Array(_)) => arg(cmd, "media"),
        _ => Ok(vec![arg(cmd, "media")?]),
    }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

impl Default for Engine {
    fn default() -> Self {
        Engine { state: Mutex::default(), renderer: Renderer::new(), preview: ImageCache::new(PREVIEW_SIDE) }
    }
}

impl Engine {
    /// The session state. A panic inside one command must not lock out every
    /// later one (saving included): edits work on a copy and store it at the
    /// end, so the state behind a poisoned lock is still whole.
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn project(&self) -> Arc<Project> {
        self.state().project.clone()
    }

    /// The decoded music of the current audio track, decoding it on first use.
    pub fn song(&self) -> Result<Option<Arc<Song>>, String> {
        let project = self.project();
        let Some((_, media)) = project.audio_track() else { return Ok(None) };
        if let Some(s) = &self.state().song
            && s.path == media.path
        {
            return Ok(Some(s.clone()));
        }
        let song = Arc::new(Song { path: media.path.clone(), data: audio::decode(Path::new(&media.path))? });
        self.state().song = Some(song.clone());
        Ok(Some(song))
    }

    /// Renders the frame at `t_ms` as `w`×`h` premultiplied RGBA.
    pub fn render(&self, t_ms: u64, w: u32, h: u32) -> Pixmap {
        let project = self.project();
        let need = project.media_between(t_ms.saturating_sub(PREVIEW_WINDOW_MS), t_ms + PREVIEW_WINDOW_MS);
        let now = project.media_between(t_ms.saturating_sub(1000), t_ms + 1000);
        // Drop pictures far away, keep the rest; load only what this frame needs now.
        self.preview.retain(&need);
        self.preview.load(&project, &now);
        self.renderer.frame(&project, &self.preview, t_ms, w, h, Quality::Fast)
    }

    /// Runs one JSON command. The reply has `project` when the project changed.
    pub fn call(&self, cmd: &Value) -> Value {
        match self.dispatch(cmd) {
            Ok(v) => v,
            Err(e) => json!({ "error": e }),
        }
    }

    fn edit(&self, cmd: &Value, f: impl FnOnce(&mut Project) -> Reply) -> Reply {
        let mut st = self.state();
        let before = (*st.project).clone();
        let mut project = before.clone();
        let result = f(&mut project)?;
        project.sync_photo_tray(&before);
        let changed = project != before;
        if changed {
            if cmd.get("history").and_then(Value::as_bool) != Some(false) {
                st.history.push(before);
            }
            st.project = Arc::new(project);
        }
        let mut reply = json!({ "result": result });
        if changed {
            reply["project"] = serde_json::to_value(&*st.project).unwrap_or(Value::Null);
        }
        Ok(reply)
    }

    fn whole(&self) -> Value {
        let st = self.state();
        json!({ "project": &*st.project, "can_undo": st.history.can_undo(), "can_redo": st.history.can_redo() })
    }

    fn replace(&self, mut project: Project) {
        project.init_photo_tray();
        let mut st = self.state();
        st.project = Arc::new(project);
        st.history.clear();
        st.song = None;
        self.preview.retain(&HashSet::new());
    }

    fn dispatch(&self, cmd: &Value) -> Reply {
        let op = cmd.get("op").and_then(Value::as_str).unwrap_or_default();
        match op {
            "new" => {
                let mut p = Project::new(arg(cmd, "width")?, arg(cmd, "height")?);
                p.settings.default_scene_ms = 2500;
                // Photos go in clean: no zoom/pan, hard cuts. Effects are opt-in.
                set_auto_effects(&mut p, false);
                self.replace(p);
                Ok(self.whole())
            }
            "open" => {
                let path: String = arg(cmd, "path")?;
                let mut p = mv_core::io::load(Path::new(&path)).map_err(|e| e.to_string())?;
                // The app has always measured the beat inside the music file.
                if let Some(beat) = &mut p.beat {
                    beat.in_file = true;
                }
                self.replace(p);
                let mut reply = self.whole();
                let missing: Vec<String> = mv_core::io::missing_media(&self.project()).iter().map(|p| p.display().to_string()).collect();
                reply["missing"] = json!(missing);
                Ok(reply)
            }
            "save" => {
                let path: String = arg(cmd, "path")?;
                mv_core::io::save(&self.project(), Path::new(&path)).map_err(|e| e.to_string())?;
                Ok(json!({}))
            }
            "get" => Ok(self.whole()),
            "undo" | "redo" => {
                let mut st = self.state();
                let mut p = (*st.project).clone();
                let done = if op == "undo" { st.history.undo(&mut p) } else { st.history.redo(&mut p) };
                st.project = Arc::new(p);
                drop(st);
                let mut reply = self.whole();
                reply["result"] = json!(done);
                Ok(reply)
            }
            "checkpoint" => {
                let mut st = self.state();
                let before = (*st.project).clone();
                st.history.push(before);
                Ok(json!({}))
            }
            "subtitle_rect" => {
                // The current lyric's box (or a sample line's) as fractions of the frame.
                let project = self.project();
                let t: u64 = arg(cmd, "t")?;
                let text = project.lyrics_at(t).next().map_or("자막 위치".to_string(), |l| l.text.clone());
                let (w, h) = (project.settings.width as f32, project.settings.height as f32);
                let r = self.renderer.subtitle_bounds(&project, &text, w, h);
                Ok(json!({ "result": [r.x / w, r.y / h, r.w / w, r.h / h] }))
            }
            "srt_text" => Ok(json!({ "result": srt::write_srt(&self.project().lyrics) })),
            "system_fonts" => {
                // Scanning reads font files: once per run is enough.
                static FONTS: std::sync::OnceLock<Vec<(String, std::path::PathBuf)>> = std::sync::OnceLock::new();
                let fonts = FONTS.get_or_init(mv_render::korean_system_fonts);
                Ok(json!({ "result": fonts.iter().map(|(n, p)| json!({ "name": n, "path": p })).collect::<Vec<_>>() }))
            }
            "font_name" => {
                let path: String = arg(cmd, "path")?;
                Ok(json!({ "result": mv_render::korean_font_name(Path::new(&path)) }))
            }
            "audio_info" => {
                let Some(song) = self.song()? else { return Ok(json!({ "duration_ms": 0 })) };
                let peaks: Vec<u8> = song.data.peaks(50).iter().map(|p| (p.clamp(0.0, 1.0) * 255.0) as u8).collect();
                Ok(json!({ "duration_ms": song.data.duration_ms(), "peaks": peaks, "bucket_ms": 50 }))
            }
            "hit" => self.hit(cmd),
            "overlay_rect" => {
                let project = self.project();
                let id: u32 = arg(cmd, "id")?;
                let o = project.overlays.iter().find(|o| o.id == id).ok_or("no overlay")?;
                if o.text.is_none() {
                    self.preview.load(&project, &HashSet::from([o.media]));
                }
                let (w, h) = (project.settings.width as f32, project.settings.height as f32);
                let r = self.renderer.overlay_bounds(&project, &self.preview, o, w, h);
                Ok(json!({ "result": r.map(|r| [r.x / w, r.y / h, r.w / w, r.h / h]) }))
            }
            "cell_rects" => {
                let project = self.project();
                let index: usize = arg(cmd, "scene")?;
                let scene = project.scenes.get(index).ok_or("no scene")?;
                let (w, h) = (project.settings.width as f32, project.settings.height as f32);
                let rects = Renderer::cell_rects(&project, scene, w, h);
                Ok(json!({ "result": rects.iter().map(|r| [r.x / w, r.y / h, r.w / w, r.h / h]).collect::<Vec<_>>() }))
            }
            _ => self.mutate(op, cmd),
        }
    }

    /// Which cell and overlay are under a point (fractions of the frame) at time `t`.
    fn hit(&self, cmd: &Value) -> Reply {
        let project = self.project();
        let t: u64 = arg(cmd, "t")?;
        let (x, y): (f32, f32) = (arg(cmd, "x")?, arg(cmd, "y")?);
        let (w, h) = (project.settings.width as f32, project.settings.height as f32);
        let overlay = project
            .overlays
            .iter()
            .rev()
            .filter(|o| o.start_ms <= t && t < o.end_ms)
            .find(|o| {
                if o.text.is_none() {
                    self.preview.load(&project, &HashSet::from([o.media]));
                }
                self.renderer.overlay_bounds(&project, &self.preview, o, w, h).is_some_and(|r| r.contains(x * w, y * h))
            })
            .map(|o| o.id);
        let (scene, cell) = match project.scene_at(t) {
            Some((i, _)) => {
                let rects = Renderer::cell_rects(&project, &project.scenes[i], w, h);
                (Some(i), rects.iter().position(|r| r.contains(x * w, y * h)))
            }
            None => (None, None),
        };
        Ok(json!({ "result": { "scene": scene, "cell": cell, "overlay": overlay } }))
    }

    fn mutate(&self, op: &str, cmd: &Value) -> Reply {
        match op {
            "add_images" => {
                let paths: Vec<String> = arg(cmd, "paths")?;
                let template: Template = opt(cmd, "template").unwrap_or_default();
                self.edit(cmd, |p| {
                    let at = opt::<usize>(cmd, "at").unwrap_or(p.scenes.len()).min(p.scenes.len());
                    let ids: Vec<_> = paths.iter().map(|path| p.add_media(&file_name(path), path, MediaKind::Image, None)).collect();
                    let range = p.insert_images(at, &ids, template);
                    Ok(json!([range.start, range.end]))
                })
            }
            "set_cell_image" => {
                let path: String = arg(cmd, "path")?;
                let (index, cell): (usize, usize) = (arg(cmd, "scene")?, arg(cmd, "cell")?);
                self.edit(cmd, |p| {
                    let id = p.add_media(&file_name(&path), &path, MediaKind::Image, None);
                    p.set_cell_media(index, cell, id);
                    Ok(Value::Null)
                })
            }
            "regroup_range" => {
                let (start, end, template): (usize, usize, Template) = (arg(cmd, "start")?, arg(cmd, "end")?, arg(cmd, "template")?);
                self.edit(cmd, |p| {
                    let r = p.regroup_range(start.min(end), start.max(end), template);
                    Ok(json!([r.start, r.end]))
                })
            }
            "set_scenes" => {
                // Several consecutive scenes edited at once (one undo step).
                let from: usize = arg(cmd, "from")?;
                let scenes: Vec<mv_core::Scene> = arg(cmd, "scenes")?;
                self.edit(cmd, |p| {
                    for (k, mut scene) in scenes.into_iter().enumerate() {
                        let old = p.scenes.get_mut(from + k).ok_or("no scene")?;
                        scene.id = old.id;
                        scene.duration_ms = scene.duration_ms.max(mv_core::MIN_SCENE_MS);
                        *old = scene;
                    }
                    Ok(Value::Null)
                })
            }
            "set_auto_effects" => {
                let on: bool = arg(cmd, "on")?;
                self.edit(cmd, |p| {
                    set_auto_effects(p, on);
                    Ok(Value::Null)
                })
            }
            "audio_split" => {
                let t: u64 = arg(cmd, "t")?;
                self.edit(cmd, |p| Ok(json!(p.split_audio(t))))
            }
            "audio_remove_part" => {
                let index: usize = arg(cmd, "index")?;
                self.edit(cmd, |p| Ok(json!(p.remove_audio_part(index))))
            }
            "audio_trim" => {
                let (start, t): (bool, u64) = (arg(cmd, "start")?, arg(cmd, "t")?);
                self.edit(cmd, |p| Ok(json!(p.trim_audio(start, t))))
            }
            "reorder_photos" => {
                let (from, to): (usize, usize) = (arg(cmd, "from")?, arg(cmd, "to")?);
                let order: Vec<u32> = arg(cmd, "order")?;
                self.edit(cmd, |p| {
                    if !p.reorder_photos(from, to, &order) {
                        return Err("사진 목록이 바뀌었습니다. 다시 열어 주세요".into());
                    }
                    Ok(Value::Null)
                })
            }
            "clear_scenes" => {
                let indices: Vec<usize> = arg(cmd, "indices")?;
                self.edit(cmd, |p| {
                    p.clear_scenes(&indices);
                    Ok(Value::Null)
                })
            }
            "move_cut" => {
                let (cut, t): (usize, u64) = (arg(cmd, "cut")?, arg(cmd, "t")?);
                self.edit(cmd, |p| Ok(json!(p.move_cut(cut, t))))
            }
            "fill_gap" => {
                let index: usize = arg(cmd, "scene")?;
                let paths: Vec<String> = arg(cmd, "paths")?;
                self.edit(cmd, |p| {
                    let ids: Vec<_> = paths.iter().map(|path| p.add_media(&file_name(path), path, MediaKind::Image, None)).collect();
                    let r = p.fill_gap(index, &ids);
                    Ok(json!([r.start, r.end]))
                })
            }
            "fill_empty" => {
                let paths: Vec<String> = arg(cmd, "paths")?;
                self.edit(cmd, |p| {
                    let ids: Vec<_> = paths.iter().map(|path| p.add_media(&file_name(path), path, MediaKind::Image, None)).collect();
                    Ok(json!(p.fill_empty(&ids)))
                })
            }
            "lyric_slots" => self.edit(cmd, |p| Ok(json!(p.lyric_slots()))),
            "tray_add" => {
                // Photos for the tray only: no scenes are made.
                let paths: Vec<String> = arg(cmd, "paths")?;
                self.edit(cmd, |p| {
                    let ids: Vec<_> = paths.iter().map(|path| p.add_media(&file_name(path), path, MediaKind::Image, None)).collect();
                    p.add_to_photo_tray(&ids);
                    Ok(json!(ids.len()))
                })
            }
            "tray_insert" => {
                // Tray photos dropped on the timeline: one-photo scenes at cut `at`, in order.
                let at: usize = arg(cmd, "at")?;
                let ids = media_list(cmd)?;
                self.edit(cmd, |p| {
                    if ids.iter().any(|&id| p.media(id).is_none()) {
                        return Err("사진을 찾을 수 없습니다".into());
                    }
                    let at = at.min(p.scenes.len());
                    Ok(json!(p.insert_images(at, &ids, Template::Single).start))
                })
            }
            "tray_fill" => {
                // Several tray photos dropped on a cell: that cell first, then the
                // scene's empty cells; the rest become scenes of the same layout after it.
                let (index, first): (usize, usize) = (arg(cmd, "scene")?, arg(cmd, "cell")?);
                let ids = media_list(cmd)?;
                self.edit(cmd, |p| {
                    if ids.iter().any(|&id| p.media(id).is_none()) {
                        return Err("사진을 찾을 수 없습니다".into());
                    }
                    let scene = p.scenes.get(index).ok_or("no scene")?;
                    let (template, duration) = (scene.template, scene.duration_ms);
                    let empty = |k: usize| scene.cells.get(k).is_none_or(|c| c.media.is_none());
                    let mut targets: Vec<usize> = (first..template.cell_count()).take(1).collect();
                    targets.extend((0..template.cell_count()).filter(|&k| k != first && empty(k)));
                    let mut rest = ids.into_iter();
                    for (k, id) in targets.into_iter().zip(rest.by_ref()) {
                        p.place_photo(index, k, id);
                    }
                    let rest: Vec<_> = rest.collect();
                    let added = p.insert_images(index + 1, &rest, template);
                    for s in &mut p.scenes[added.clone()] {
                        s.duration_ms = duration;
                    }
                    Ok(json!(added.len()))
                })
            }
            "tray_place" => {
                // A tray photo dropped on a cell: fills it, or replaces its photo
                // (which goes back to the tray).
                let (media, index, cell): (u32, usize, usize) = (arg(cmd, "media")?, arg(cmd, "scene")?, arg(cmd, "cell")?);
                self.edit(cmd, |p| {
                    if p.media(media).is_none() {
                        return Err("사진을 찾을 수 없습니다".into());
                    }
                    Ok(json!(p.place_photo(index, cell, media)))
                })
            }
            "fill_cells" => {
                // Photos for a scene's cells: the tapped cell first, then its empty
                // cells; photos left over become new scenes of the same layout after it.
                let paths: Vec<String> = arg(cmd, "paths")?;
                let index: usize = arg(cmd, "scene")?;
                let first: usize = opt(cmd, "cell").unwrap_or(0);
                self.edit(cmd, |p| {
                    let scene = p.scenes.get(index).ok_or("no scene")?;
                    let template = scene.template;
                    let empty = |k: usize| scene.cells.get(k).is_none_or(|c| c.media.is_none());
                    let mut targets: Vec<usize> = (first..template.cell_count()).take(1).collect();
                    targets.extend((0..template.cell_count()).filter(|&k| k != first && empty(k)));
                    let ids: Vec<_> = paths.iter().map(|path| p.add_media(&file_name(path), path, MediaKind::Image, None)).collect();
                    let mut ids = ids.into_iter();
                    for (k, id) in targets.into_iter().zip(ids.by_ref()) {
                        p.set_cell_media(index, k, id);
                    }
                    let rest: Vec<_> = ids.collect();
                    let duration = p.scenes[index].duration_ms;
                    let added = p.insert_images(index + 1, &rest, template);
                    for s in &mut p.scenes[added.clone()] {
                        s.duration_ms = duration;
                    }
                    Ok(json!(added.len()))
                })
            }
            "set_audio" => {
                let path: String = arg(cmd, "path")?;
                let name: String = opt(cmd, "name").unwrap_or_else(|| file_name(&path));
                let data = audio::decode(Path::new(&path))?;
                let duration = data.duration_ms();
                let beat = mv_media::detect_bpm(&data);
                let reply = self.edit(cmd, |p| {
                    // The photos keep their lengths: stretching them to the song is the
                    // explicit "음악 길이에 맞추기" (one photo would fill the whole song).
                    if let Some(old) = p.audio.take() {
                        p.remove_media(old.media);
                    }
                    let id = p.add_media(&name, &path, MediaKind::Audio, Some(duration));
                    p.set_audio(id);
                    p.beat = beat.map(|(bpm, offset_ms)| mv_core::Beat { bpm, offset_ms, in_file: true });
                    Ok(json!({ "duration_ms": duration, "bpm": beat.map(|b| b.0) }))
                })?;
                self.state().song = Some(Arc::new(Song { path, data }));
                Ok(reply)
            }
            "remove_audio" => self.edit(cmd, |p| {
                if let Some(a) = p.audio.take() {
                    p.remove_media(a.media);
                }
                p.beat = None;
                Ok(Value::Null)
            }),
            "detect_beat" => {
                let Some(song) = self.song()? else { return Err("음악을 먼저 넣어 주세요".into()) };
                let beat = mv_media::detect_bpm(&song.data);
                self.edit(cmd, |p| {
                    p.beat = beat.map(|(bpm, offset_ms)| mv_core::Beat { bpm, offset_ms, in_file: true });
                    Ok(json!(beat.map(|b| b.0)))
                })
            }
            "import_srt" => {
                let path: String = arg(cmd, "path")?;
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                let lyrics = srt::parse_srt(&mv_media::decode_text(&bytes)).map_err(|e| e.to_string())?;
                self.edit(cmd, |p| {
                    p.lyrics = lyrics;
                    Ok(json!(p.lyrics.len()))
                })
            }
            "lyrics_from_taps" => {
                let lines: Vec<String> = arg(cmd, "lines")?;
                let taps: Vec<u64> = arg(cmd, "taps")?;
                self.edit(cmd, |p| {
                    let last = p.audio_range().map_or(p.total_ms(), |(_, e)| e);
                    p.lyrics = mv_core::lyrics_from_taps(&lines, &taps, last);
                    Ok(json!(p.lyrics.len()))
                })
            }
            "set_lyrics" => {
                let lyrics: Vec<mv_core::Lyric> = arg(cmd, "lyrics")?;
                self.edit(cmd, |p| {
                    p.lyrics = lyrics;
                    p.lyrics.sort_by_key(|l| (l.start_ms, l.end_ms));
                    Ok(Value::Null)
                })
            }
            "fit_audio" => self.edit(cmd, |p| Ok(json!(p.fit_to_audio()))),
            "sync_lyrics" => {
                let first: usize = opt(cmd, "first").unwrap_or(0);
                self.edit(cmd, |p| {
                    let r = p.sync_to_lyrics(first);
                    // More lyrics than photos: the last photo ends with its own line
                    // instead of filling the rest of the song.
                    if r.synced > 0 && r.lyrics_left > 0 {
                        let k = r.synced - 1;
                        let end = p.lyrics.get(first + k).map_or(0, |l| l.end_ms);
                        let start = p.scene_start_ms(k);
                        if end > start {
                            p.set_scene_duration(k, end - start);
                        }
                    }
                    Ok(json!({ "synced": r.synced, "lyrics_left": r.lyrics_left, "scenes_left": r.scenes_left }))
                })
            }
            "sync_beats" => {
                let per: u32 = opt(cmd, "per").unwrap_or(4);
                self.edit(cmd, |p| Ok(json!(p.sync_to_beats(per))))
            }
            "regroup" => {
                let template: Template = arg(cmd, "template")?;
                self.edit(cmd, |p| {
                    // Keeps the video's length (stretching to the song is "음악 길이에 맞추기").
                    p.regroup(template);
                    Ok(Value::Null)
                })
            }
            "spread" => {
                let total: u64 = arg(cmd, "total_ms")?;
                self.edit(cmd, |p| {
                    p.spread_evenly(total);
                    Ok(Value::Null)
                })
            }
            "remove_scenes" => {
                let indices: Vec<usize> = arg(cmd, "indices")?;
                self.edit(cmd, |p| {
                    p.remove_scenes(&indices);
                    Ok(Value::Null)
                })
            }
            "move_scene" => {
                let (from, to): (usize, usize) = (arg(cmd, "from")?, arg(cmd, "to")?);
                self.edit(cmd, |p| {
                    p.move_scene(from, to);
                    Ok(Value::Null)
                })
            }
            "duplicate" => {
                let index: usize = arg(cmd, "index")?;
                self.edit(cmd, |p| Ok(json!(p.duplicate_scene(index))))
            }
            "split" => {
                let t: u64 = arg(cmd, "t")?;
                self.edit(cmd, |p| Ok(json!(p.split_at(t))))
            }
            "set_duration" => {
                let (index, ms): (usize, u64) = (arg(cmd, "index")?, arg(cmd, "ms")?);
                self.edit(cmd, |p| {
                    p.set_scene_duration(index, ms);
                    Ok(Value::Null)
                })
            }
            "set_template" => {
                let (index, template): (usize, Template) = (arg(cmd, "index")?, arg(cmd, "template")?);
                self.edit(cmd, |p| {
                    let (before, time) = (p.scenes.len(), p.scenes.get(index).map_or(0, |s| s.duration_ms));
                    p.set_template(index, template);
                    // Photos that no longer fit became scenes after it: they share
                    // the scene's time, so everything later keeps its timing.
                    let n = (p.scenes.len() - before + 1) as u64;
                    if n > 1 && time >= n * mv_core::MIN_SCENE_MS {
                        for (k, s) in p.scenes[index..index + n as usize].iter_mut().enumerate() {
                            s.duration_ms = time * (k as u64 + 1) / n - time * k as u64 / n;
                        }
                    }
                    Ok(Value::Null)
                })
            }
            "fill_from_next" => {
                let index: usize = arg(cmd, "index")?;
                self.edit(cmd, |p| Ok(json!(p.fill_from_next(index))))
            }
            "set_scene" => {
                let index: usize = arg(cmd, "index")?;
                let mut scene: mv_core::Scene = arg(cmd, "scene")?;
                self.edit(cmd, |p| {
                    let old = p.scenes.get_mut(index).ok_or("no scene")?;
                    scene.id = old.id;
                    scene.duration_ms = scene.duration_ms.max(mv_core::MIN_SCENE_MS);
                    *old = scene;
                    Ok(Value::Null)
                })
            }
            "set_all_transitions" => {
                let t: mv_core::Transition = arg(cmd, "transition")?;
                self.edit(cmd, |p| {
                    p.set_all_transitions(t);
                    Ok(Value::Null)
                })
            }
            "set_all_looks" => {
                let look: mv_core::Look = arg(cmd, "look")?;
                self.edit(cmd, |p| {
                    p.settings.look = look;
                    for s in &mut p.scenes {
                        s.look = None;
                    }
                    Ok(Value::Null)
                })
            }
            "set_settings" => {
                let settings: mv_core::Settings = arg(cmd, "settings")?;
                self.edit(cmd, |p| {
                    p.settings = settings;
                    Ok(Value::Null)
                })
            }
            "set_audio_track" => {
                let track: mv_core::AudioTrack = arg(cmd, "track")?;
                self.edit(cmd, |p| {
                    let a = p.audio.as_mut().ok_or("no audio")?;
                    *a = mv_core::AudioTrack { media: a.media, ..track };
                    Ok(Value::Null)
                })
            }
            "set_subtitle" => {
                let style: mv_core::SubtitleStyle = arg(cmd, "style")?;
                self.edit(cmd, |p| {
                    p.subtitle = style;
                    Ok(Value::Null)
                })
            }
            "add_text" => {
                let text: String = arg(cmd, "text")?;
                let (start, dur): (u64, u64) = (arg(cmd, "start")?, opt(cmd, "duration").unwrap_or(3000));
                self.edit(cmd, |p| Ok(json!(p.add_text_overlay(&text, start, dur))))
            }
            "add_sticker" => {
                let path: String = arg(cmd, "path")?;
                let (start, dur): (u64, u64) = (arg(cmd, "start")?, opt(cmd, "duration").unwrap_or(4000));
                self.edit(cmd, |p| {
                    let id = p.add_media(&file_name(&path), &path, MediaKind::Image, None);
                    Ok(json!(p.add_overlay(id, start, dur)))
                })
            }
            "set_overlay" => {
                let o: mv_core::Overlay = arg(cmd, "overlay")?;
                self.edit(cmd, |p| {
                    let i = p.overlay_index(o.id).ok_or("no overlay")?;
                    p.overlays[i] = o;
                    Ok(Value::Null)
                })
            }
            "remove_overlay" => {
                let id: u32 = arg(cmd, "id")?;
                self.edit(cmd, |p| {
                    p.overlays.retain(|o| o.id != id);
                    Ok(Value::Null)
                })
            }
            "overlay_to_front" => {
                let id: u32 = arg(cmd, "id")?;
                self.edit(cmd, |p| {
                    let i = p.overlay_index(id).ok_or("no overlay")?;
                    let o = p.overlays.remove(i);
                    p.overlays.push(o);
                    Ok(Value::Null)
                })
            }
            _ => Err(format!("unknown command '{op}'")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(e: &Engine, cmd: Value) -> Value {
        let r = e.call(&cmd);
        assert!(r.get("error").is_none(), "{cmd}: {r}");
        r
    }

    #[test]
    fn edits_undo_and_report_changes() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1080, "height": 1920 }));
        let r = run(&e, json!({ "op": "add_images", "paths": ["/x/a.jpg", "/x/b.jpg", "/x/c.jpg"] }));
        assert_eq!(r["result"], json!([0, 3]));
        assert_eq!(r["project"]["scenes"].as_array().unwrap().len(), 3);
        assert_eq!(r["project"]["media"][0]["name"], "a.jpg");

        let r = run(&e, json!({ "op": "split", "t": 1000 }));
        assert_eq!(r["project"]["scenes"].as_array().unwrap().len(), 4);
        // No change → no project in the reply and no undo step.
        let r = run(&e, json!({ "op": "move_scene", "from": 1, "to": 1 }));
        assert!(r.get("project").is_none());

        let r = run(&e, json!({ "op": "undo" }));
        assert_eq!(r["project"]["scenes"].as_array().unwrap().len(), 3);
        assert_eq!(r["can_redo"], true);
        let r = run(&e, json!({ "op": "redo" }));
        assert_eq!(r["project"]["scenes"].as_array().unwrap().len(), 4);

        // Slider-style edits skip history after one checkpoint.
        run(&e, json!({ "op": "checkpoint" }));
        let mut scene = e.project().scenes[0].clone();
        for ms in [900, 1200, 1500] {
            scene.duration_ms = ms;
            run(&e, json!({ "op": "set_scene", "index": 0, "scene": scene, "history": false }));
        }
        assert_eq!(e.project().scenes[0].duration_ms, 1500);
        run(&e, json!({ "op": "undo" }));
        assert_eq!(e.project().scenes[0].duration_ms, 1000, "one undo reverts the whole drag");

        let r = e.call(&json!({ "op": "nope" }));
        assert!(r["error"].as_str().unwrap().contains("nope"));
    }

    #[test]
    fn fill_cells_tapped_then_empty_then_new_scenes() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1080, "height": 1920 }));
        run(&e, json!({ "op": "add_images", "paths": ["/a.jpg"] }));
        run(&e, json!({ "op": "set_template", "index": 0, "template": "Rows3" }));
        let r = run(&e, json!({ "op": "fill_cells", "scene": 0, "cell": 2, "paths": ["/b.jpg", "/c.jpg", "/d.jpg", "/e.jpg"] }));
        assert_eq!(r["result"], 1, "one scene for the leftovers");
        let p = e.project();
        let name = |id: Option<u32>| p.media(id.unwrap()).unwrap().name.clone();
        let cells: Vec<String> = p.scenes[0].cells.iter().map(|c| name(c.media)).collect();
        assert_eq!(cells, ["a.jpg", "c.jpg", "b.jpg"]);
        assert_eq!(p.scenes[1].template, Template::Rows3);
        assert_eq!(p.scenes[1].cells.len(), 2);
        assert_eq!(p.scenes[1].duration_ms, p.scenes[0].duration_ms);
    }

    #[test]
    fn tray_add_place_and_undo() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1080, "height": 1920 }));
        run(&e, json!({ "op": "add_images", "paths": ["/a.jpg"] }));
        let r = run(&e, json!({ "op": "tray_add", "paths": ["/b.jpg", "/c.jpg"] }));
        assert_eq!(r["project"]["scenes"].as_array().unwrap().len(), 1, "no scenes made");
        let tray = |e: &Engine| e.project().photo_tray.clone().unwrap();
        let ids = tray(&e);
        assert_eq!(ids.len(), 2);

        let a = e.project().scenes[0].cells[0].media.unwrap();
        run(&e, json!({ "op": "tray_place", "media": ids[0], "scene": 0, "cell": 0 }));
        assert_eq!(e.project().scenes[0].cells[0].media, Some(ids[0]));
        assert_eq!(tray(&e), vec![ids[1], a], "the replaced photo goes back to the end");

        run(&e, json!({ "op": "undo" }));
        assert_eq!(tray(&e), ids, "undo restores cell and tray together");
        run(&e, json!({ "op": "redo" }));
        assert_eq!(tray(&e), vec![ids[1], a]);

        // Deleting the scene returns its photo.
        run(&e, json!({ "op": "remove_scenes", "indices": [0] }));
        assert_eq!(tray(&e), vec![ids[1], a, ids[0]]);
    }

    #[test]
    fn new_projects_are_clean_and_effects_switch() {
        use mv_core::{Motion, TransitionKind};
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1080, "height": 1920 }));
        run(&e, json!({ "op": "add_images", "paths": ["/a.jpg", "/b.jpg", "/c.jpg"] }));
        let p = e.project();
        assert!(p.scenes.iter().all(|s| s.cells[0].motion == Motion::None && s.transition.kind == TransitionKind::None));
        run(&e, json!({ "op": "set_auto_effects", "on": true }));
        assert!(e.project().scenes.iter().all(|s| s.cells[0].motion == Motion::Auto));
        let r = run(&e, json!({ "op": "regroup_range", "start": 2, "end": 1, "template": "Columns2" }));
        assert_eq!(r["result"], json!([1, 2]));
        assert_eq!(e.project().scenes.len(), 2);
    }

    #[test]
    fn one_photo_is_not_stretched_over_the_song_or_lyrics() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1080, "height": 1920 }));
        run(&e, json!({ "op": "add_images", "paths": ["/a.jpg"] }));
        let lyrics = json!([
            { "start_ms": 1000, "end_ms": 4000, "text": "하나" },
            { "start_ms": 4000, "end_ms": 8000, "text": "둘" },
        ]);
        run(&e, json!({ "op": "set_lyrics", "lyrics": lyrics }));
        let r = run(&e, json!({ "op": "sync_lyrics" }));
        assert_eq!(r["result"]["lyrics_left"], 1);
        assert_eq!(e.project().scenes[0].duration_ms, 4000, "ends with its own line");

        let ids = {
            run(&e, json!({ "op": "tray_add", "paths": ["/b.jpg"] }));
            e.project().photo_tray.clone().unwrap()
        };
        let r = run(&e, json!({ "op": "tray_insert", "media": ids[0], "at": 0 }));
        assert_eq!(r["result"], 0);
        assert_eq!(e.project().scenes.len(), 2);
        assert!(e.project().photo_tray.clone().unwrap().is_empty());
    }

    #[test]
    fn several_tray_photos_at_once() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1080, "height": 1920 }));
        run(&e, json!({ "op": "add_images", "paths": ["/a.jpg"], "template": "Rows3" }));
        run(&e, json!({ "op": "tray_add", "paths": ["/b.jpg", "/c.jpg", "/d.jpg", "/e.jpg", "/f.jpg"] }));
        let ids = e.project().photo_tray.clone().unwrap();
        let r = run(&e, json!({ "op": "tray_fill", "media": [ids[0], ids[1], ids[2]], "scene": 0, "cell": 1 }));
        assert_eq!(r["result"], 1, "the third photo starts a new scene");
        let p = e.project();
        assert_eq!(p.scenes[0].cells.iter().map(|c| c.media).collect::<Vec<_>>(), [p.scenes[0].cells[0].media, Some(ids[0]), Some(ids[1])]);
        assert_eq!(p.scenes[1].cells[0].media, Some(ids[2]));
        run(&e, json!({ "op": "tray_insert", "media": [ids[3], ids[4]], "at": 0 }));
        assert_eq!(e.project().scenes.len(), 4);
        assert!(e.project().photo_tray.clone().unwrap().is_empty());
        run(&e, json!({ "op": "undo" }));
        assert_eq!(e.project().photo_tray.clone().unwrap(), vec![ids[3], ids[4]]);
    }

    #[test]
    fn lyrics_round_trip_as_srt() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1080, "height": 1920 }));
        let lyrics =
            json!([{ "start_ms": 1500, "end_ms": 4000, "text": "첫 줄" }, { "start_ms": 6000, "end_ms": 9250, "text": "둘째 줄" }]);
        run(&e, json!({ "op": "set_lyrics", "lyrics": lyrics }));
        let text = run(&e, json!({ "op": "srt_text" }))["result"].as_str().unwrap().to_string();
        assert!(text.starts_with("1\n00:00:01,500 --> 00:00:04,000\n첫 줄\n"), "{text}");
        assert_eq!(srt::parse_srt(&text).unwrap(), e.project().lyrics, "a gap between lines survives");
    }

    #[test]
    fn hit_finds_cells_and_text() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1000, "height": 1000 }));
        run(&e, json!({ "op": "add_images", "paths": ["/a.jpg", "/b.jpg"], "template": "Columns2" }));
        let r = run(&e, json!({ "op": "hit", "t": 100, "x": 0.75, "y": 0.5 }));
        assert_eq!(r["result"]["scene"], 0);
        assert_eq!(r["result"]["cell"], 1);
        let id = run(&e, json!({ "op": "add_text", "text": "안녕", "start": 0 }))["result"].clone();
        let o = &e.project().overlays[0];
        let r = run(&e, json!({ "op": "hit", "t": 500, "x": o.x, "y": o.y - 0.03 }));
        assert_eq!(r["result"]["overlay"], id);
    }

    #[test]
    fn renders_preview_frames() {
        let dir = std::env::temp_dir().join("mv-mobile-render-test");
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("red.png");
        let mut p = Pixmap::new(40, 30).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        p.save_png(&img).unwrap();
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 400, "height": 300 }));
        run(&e, json!({ "op": "add_images", "paths": [img.to_string_lossy()] }));
        let frame = e.render(1000, 80, 60);
        let c = frame.pixel(40, 30).unwrap();
        assert_eq!((c.red(), c.green(), c.blue()), (255, 0, 0));
    }

    #[test]
    fn layout_changes_keep_the_timing() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 1080, "height": 1920 }));
        run(&e, json!({ "op": "add_images", "paths": ["/a.jpg", "/b.jpg", "/c.jpg", "/d.jpg"], "template": "Grid4" }));
        run(&e, json!({ "op": "add_images", "paths": ["/e.jpg"] }));
        // 4 photos in one 2.5 s scene → two 2-cell scenes sharing those 2.5 s.
        run(&e, json!({ "op": "set_template", "index": 0, "template": "Columns2" }));
        let p = e.project();
        assert_eq!(p.scenes.iter().map(|s| s.duration_ms).collect::<Vec<_>>(), [1250, 1250, 2500]);
        assert_eq!(p.scene_start_ms(2), 2500, "the scene after it starts when it did");
        // Regrouping everything keeps the video's length.
        run(&e, json!({ "op": "regroup", "template": "Single" }));
        assert_eq!((e.project().scenes.len(), e.project().total_ms()), (5, 5000));
    }

    #[test]
    fn a_panic_does_not_lock_the_engine() {
        let e = Engine::default();
        run(&e, json!({ "op": "new", "width": 100, "height": 100 }));
        run(&e, json!({ "op": "add_images", "paths": ["/a.jpg"] }));
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = e.state();
            panic!("inside a command");
        }));
        assert!(crashed.is_err());
        let r = run(&e, json!({ "op": "split", "t": 1000 }));
        assert_eq!(r["project"]["scenes"].as_array().unwrap().len(), 2, "editing goes on");
    }

    #[test]
    fn opened_projects_keep_the_beat_with_the_music() {
        let dir = std::env::temp_dir().join(format!("mv-mobile-beat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("p.mvproj");
        // Saved by an older version: the beat has no `in_file`.
        std::fs::write(&file, r#"{"version":1,"beat":{"bpm":120.0,"offset_ms":100}}"#).unwrap();
        let e = Engine::default();
        run(&e, json!({ "op": "open", "path": file.to_string_lossy() }));
        assert_eq!(e.project().beat.map(|b| b.in_file), Some(true));
        std::fs::remove_dir_all(dir).ok();
    }
}

//! MP4 export: frames are rendered in parallel and piped to ffmpeg, which
//! encodes H.264 and mixes in the music.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use mv_core::Project;
use mv_media::{MediaError, command};
use mv_render::{ImageCache, Quality, Renderer};
use rayon::prelude::*;
use tiny_skia::Pixmap;

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("장면이 없습니다. 사진을 먼저 넣어 주세요.")]
    Empty,
    #[error("사진을 열 수 없습니다:\n{0}")]
    Images(String),
    #[error("출력을 취소했습니다.")]
    Cancelled,
    #[error(transparent)]
    Media(#[from] MediaError),
    #[error("인코딩 실패: {0}")]
    Encode(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub frame: u64,
    pub total: u64,
    pub elapsed_s: f32,
}

#[derive(Clone, Debug)]
pub struct Encoder {
    pub name: &'static str,
    args: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportQuality {
    /// Smaller files for sharing.
    Small,
    #[default]
    Standard,
    /// Larger files, closest to the source pictures.
    High,
}

impl ExportQuality {
    pub const ALL: [ExportQuality; 3] = [ExportQuality::Small, ExportQuality::Standard, ExportQuality::High];

    pub fn label(self) -> &'static str {
        match self {
            ExportQuality::Small => "작은 파일",
            ExportQuality::Standard => "표준",
            ExportQuality::High => "고화질",
        }
    }
}

/// Picks the best H.264 encoder this ffmpeg build offers, tuned for `quality`
/// at a `width`×`height` output.
pub fn pick_encoder(ffmpeg: &Path, quality: ExportQuality, width: u32, height: u32) -> Encoder {
    let list = command(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let has = |name: &str| list.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect();
    let (crf, cq, mbps_1080) = match quality {
        ExportQuality::Small => (26, 28, 4.0),
        ExportQuality::Standard => (20, 22, 10.0),
        ExportQuality::High => (16, 18, 20.0),
    };
    let rate = format!("{:.1}M", mbps_1080 * (width * height) as f32 / (1920.0 * 1080.0));
    let (crf, cq) = (crf.to_string(), cq.to_string());
    let options: [(&'static str, Vec<String>); 6] = [
        ("libx264", s(&["-preset", "medium", "-crf", &crf])),
        ("h264_mf", s(&["-b:v", &rate])),
        ("h264_nvenc", s(&["-preset", "p5", "-cq", &cq])),
        ("h264_qsv", s(&["-global_quality", &cq])),
        ("h264_amf", s(&["-quality", "quality", "-rc", "cqp", "-qp_i", &cq, "-qp_p", &cq])),
        ("libopenh264", s(&["-b:v", &rate])),
    ];
    for (name, args) in options {
        if has(name) {
            return Encoder { name, args };
        }
    }
    Encoder { name: "mpeg4", args: s(&["-q:v", "3"]) }
}

fn secs(ms: u64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

/// Builds the ffmpeg arguments for this project.
fn ffmpeg_args(project: &Project, width: u32, height: u32, fps: u32, encoder: &Encoder, output: &Path) -> Vec<String> {
    let fps = fps.max(1);
    let total = project.total_ms();
    let mut a: Vec<String> = ["-y", "-hide_banner", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba"].map(String::from).to_vec();
    a.extend(["-s".into(), format!("{width}x{height}"), "-framerate".into(), fps.to_string(), "-i".into(), "pipe:0".into()]);
    let audio = project.audio_track().filter(|_| project.audio_range().is_some());
    if let Some((track, media)) = audio {
        let (start, end) = project.audio_range().unwrap();
        let parts = project.audio_parts();
        // A song with parts cut out: each kept part trimmed, then joined.
        let cut = parts.len() > 1;
        let mut filters = if cut {
            a.extend(["-i".into(), media.path.clone()]);
            vec![]
        } else {
            a.extend(["-ss".into(), secs(track.source_start_ms), "-i".into(), media.path.clone()]);
            vec![format!("atrim=0:{}", secs(end - start))]
        };
        if track.fade_in_ms > 0 {
            filters.push(format!("afade=t=in:st=0:d={}", secs(track.fade_in_ms)));
        }
        if start > 0 {
            filters.push(format!("adelay={start}|{start}"));
        }
        filters.push(format!("volume={:.3}", track.volume));
        let fade = track.fade_out_ms.min(total);
        if fade > 0 {
            filters.push(format!("afade=t=out:st={}:d={}", secs(total.min(end) - fade.min(total.min(end))), secs(fade)));
        }
        filters.push("apad".into());
        if cut {
            let pieces: String = parts
                .iter()
                .enumerate()
                .map(|(i, p)| format!("[1:a]atrim={}:{},asetpts=PTS-STARTPTS[p{i}];", secs(p.start_ms), secs(p.end_ms)))
                .collect();
            let inputs: String = (0..parts.len()).map(|i| format!("[p{i}]")).collect();
            let graph = format!("{pieces}{inputs}concat=n={}:v=0:a=1,{}[aout]", parts.len(), filters.join(","));
            a.extend(["-map".into(), "0:v".into(), "-filter_complex".into(), graph, "-map".into(), "[aout]".into()]);
        } else {
            a.extend(["-map".into(), "0:v".into(), "-map".into(), "1:a".into(), "-af".into(), filters.join(",")]);
        }
        a.extend(["-c:a", "aac", "-b:a", "192k"].map(String::from));
    }
    a.extend(["-c:v".into(), encoder.name.into()]);
    a.extend(encoder.args.iter().cloned());
    a.extend(["-pix_fmt", "yuv420p", "-movflags", "+faststart"].map(String::from));
    a.extend(["-t".into(), secs(total), output.to_string_lossy().into_owned()]);
    a
}

pub struct ExportOptions {
    pub output: PathBuf,
    pub ffmpeg: Option<PathBuf>,
    pub quality: ExportQuality,
    /// Output size instead of the project's (same aspect ratio expected).
    pub size: Option<(u32, u32)>,
    /// Frame rate instead of the project's.
    pub fps: Option<u32>,
}

/// Export sizes offered for a project: `(label, width, height)`, from small to large,
/// keeping the project's aspect ratio and even dimensions.
pub fn size_choices(project: &Project) -> Vec<(String, u32, u32)> {
    let (w, h) = (project.settings.width as f32, project.settings.height as f32);
    let short = w.min(h);
    let mut out: Vec<(String, u32, u32)> = [(720.0, "720p"), (1080.0, "1080p"), (1440.0, "2K"), (2160.0, "4K")]
        .into_iter()
        .map(|(target, name)| {
            let k = target / short;
            (name.to_string(), ((w * k / 2.0).round() * 2.0) as u32, ((h * k / 2.0).round() * 2.0) as u32)
        })
        .collect();
    out.retain(|(_, a, b)| *a <= 4096 && *b <= 4096);
    out
}

/// Renders and encodes the whole project. `progress` is called regularly; set
/// `cancel` to stop. Returns the encoder used.
pub fn export(
    project: &Project,
    options: &ExportOptions,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<&'static str, ExportError> {
    let total_ms = project.total_ms();
    if project.scenes.is_empty() || total_ms == 0 {
        return Err(ExportError::Empty);
    }
    let ffmpeg = match &options.ffmpeg {
        Some(p) => p.clone(),
        None => mv_media::find_ffmpeg()?,
    };
    // yuv420p needs even dimensions.
    let (w, h) = options.size.unwrap_or((project.settings.width, project.settings.height));
    let width = w.max(2) & !1;
    let height = h.max(2) & !1;
    let fps = options.fps.unwrap_or(project.settings.fps).max(1) as u64;
    let frames = (total_ms * fps).div_ceil(1000);

    // Pictures are decoded only around the frames being rendered, so memory
    // stays small however many photos the project has. Fail early on missing files.
    let missing: Vec<String> = project
        .media_between(0, u64::MAX)
        .iter()
        .filter_map(|id| project.media(*id))
        .filter(|m| !Path::new(&m.path).exists())
        .map(|m| m.path.clone())
        .collect();
    if !missing.is_empty() {
        return Err(ExportError::Images(missing.join("\n")));
    }
    let images = ImageCache::new(ImageCache::side_for_output(width, height));
    let renderer = Renderer::new();
    let encoder = pick_encoder(&ffmpeg, options.quality, width, height);

    let mut child = command(&ffmpeg)
        .args(ffmpeg_args(project, width, height, fps as u32, &encoder, &options.output))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stderr = child.stderr.take().expect("piped");
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        stderr.read_to_string(&mut s).ok();
        s
    });
    let mut stdin = child.stdin.take().expect("piped");
    let started = Instant::now();
    let batch = (rayon::current_num_threads() * 2).max(4) as u64;

    let mut result = Ok(());
    let mut frame = 0;
    while frame < frames {
        if cancel.load(Ordering::Relaxed) {
            result = Err(ExportError::Cancelled);
            break;
        }
        let end = (frame + batch).min(frames);
        let need = project.media_between(frame * 1000 / fps, end * 1000 / fps);
        images.retain(&need);
        let failed = images.load(project, &need);
        if !failed.is_empty() {
            result = Err(ExportError::Images(failed.join("\n")));
            break;
        }
        let rendered: Vec<Pixmap> = (frame..end)
            .into_par_iter()
            .map(|f| {
                let mut p = Pixmap::new(width, height).expect("size");
                renderer.render(project, &images, f * 1000 / fps, &mut p, Quality::High);
                p
            })
            .collect();
        if let Err(e) = rendered.iter().try_for_each(|p| stdin.write_all(p.data())) {
            result = Err(e.into());
            break;
        }
        frame = end;
        progress(Progress { frame, total: frames, elapsed_s: started.elapsed().as_secs_f32() });
    }
    drop(stdin);
    if result.is_err() {
        child.kill().ok();
    }
    let status = child.wait()?;
    let err = err_thread.join().unwrap_or_default();
    match result {
        Err(ExportError::Io(_)) | Ok(()) if !status.success() => {
            std::fs::remove_file(&options.output).ok();
            Err(ExportError::Encode(err.trim().to_string()))
        }
        Err(e) => {
            std::fs::remove_file(&options.output).ok();
            Err(e)
        }
        Ok(()) => Ok(encoder.name),
    }
}

/// Writes a single frame as PNG (for checking a look without exporting).
pub fn save_frame_png(project: &Project, t_ms: u64, path: &Path) -> Result<(), ExportError> {
    let (w, h) = (project.settings.width, project.settings.height);
    let images = ImageCache::new(ImageCache::side_for_output(w, h));
    let failed = images.load(project, &project.media_between(t_ms, t_ms));
    if !failed.is_empty() {
        return Err(ExportError::Images(failed.join("\n")));
    }
    let frame = Renderer::new().frame(project, &images, t_ms, w, h, Quality::High);
    frame.save_png(path).map_err(|e| ExportError::Encode(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mv_core::MediaKind;

    #[test]
    fn export_sizes_keep_the_aspect() {
        let p = Project::new(1080, 1920);
        let sizes = size_choices(&p);
        assert_eq!(sizes[0], ("720p".to_string(), 720, 1280));
        assert!(sizes.iter().all(|(_, w, h)| w % 2 == 0 && h % 2 == 0 && *h <= 4096));
    }

    #[test]
    fn audio_args_join_cut_parts() {
        let mut p = Project::new(1280, 720);
        let id = p.add_media("a", "/a.png", MediaKind::Image, None);
        p.insert_images(0, &[id], mv_core::Template::Single);
        p.set_scene_duration(0, 6000);
        let song = p.add_media("s", "/song.mp3", MediaKind::Audio, Some(10_000));
        p.set_audio(song);
        p.split_audio(2000);
        p.split_audio(4000);
        p.remove_audio_part(1);
        let args = ffmpeg_args(&p, 1280, 720, 30, &Encoder { name: "libx264", args: vec![] }, Path::new("o.mp4")).join(" ");
        assert!(args.contains("-i /song.mp3"), "{args}");
        assert!(args.contains("[1:a]atrim=0.000:2.000,asetpts=PTS-STARTPTS[p0];[1:a]atrim=4.000:10.000,asetpts=PTS-STARTPTS[p1];[p0][p1]concat=n=2:v=0:a=1,volume="), "{args}");
        assert!(args.contains("-map [aout]"), "{args}");
    }

    #[test]
    fn audio_args_trim_delay_and_fade() {
        let mut p = Project::new(1280, 720);
        let id = p.add_media("a", "/a.png", MediaKind::Image, None);
        p.insert_images(0, &[id, id], mv_core::Template::Single);
        let song = p.add_media("s", "/song.mp3", MediaKind::Audio, Some(60_000));
        p.set_audio(song);
        let a = p.audio.as_mut().unwrap();
        a.source_start_ms = 2000;
        a.timeline_start_ms = 500;
        let args = ffmpeg_args(&p, 1280, 720, 30, &Encoder { name: "libx264", args: vec![] }, Path::new("o.mp4")).join(" ");
        assert!(args.contains("-ss 2.000 -i /song.mp3"), "{args}");
        assert!(args.contains("atrim=0:58.000,adelay=500|500,volume=1.000,afade=t=out:st=4.500:d=1.500,apad"), "{args}");
        assert!(args.ends_with("-t 6.000 o.mp4"), "{args}");
    }
}

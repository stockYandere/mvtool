//! `mvtool`: make a music video from the command line, or render a saved project.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use mv_core::{MediaKind, Project, Template, Transition, TransitionKind, natural_cmp, srt};
use mv_export::{ExportOptions, export, save_frame_png};

#[derive(Parser)]
#[command(name = "mvtool", version, about = "사진 + 음악 + 가사로 뮤직비디오 만들기")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 사진(또는 폴더)·음악·가사로 바로 영상을 만듭니다.
    Quick(QuickArgs),
    /// 저장한 프로젝트(.mvproj)를 MP4로 출력합니다.
    Render {
        project: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// 한 장면을 PNG로 저장합니다 (미리 확인용).
    Frame {
        project: PathBuf,
        /// 시간(초)
        #[arg(long, default_value_t = 0.0)]
        at: f64,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// 음악의 BPM과 첫 박자를 추정합니다.
    Bpm { music: PathBuf },
}

#[derive(Clone, Copy, ValueEnum)]
enum TemplateArg {
    Single,
    Columns2,
    Rows2,
    Columns3,
    Rows3,
    BigLeft3,
    BigTop3,
    Grid4,
    Grid6,
}

impl From<TemplateArg> for Template {
    fn from(t: TemplateArg) -> Self {
        match t {
            TemplateArg::Single => Template::Single,
            TemplateArg::Columns2 => Template::Columns2,
            TemplateArg::Rows2 => Template::Rows2,
            TemplateArg::Columns3 => Template::Columns3,
            TemplateArg::Rows3 => Template::Rows3,
            TemplateArg::BigLeft3 => Template::BigLeft3,
            TemplateArg::BigTop3 => Template::BigTop3,
            TemplateArg::Grid4 => Template::Grid4,
            TemplateArg::Grid6 => Template::Grid6,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum TransitionArg {
    None,
    Crossfade,
    FadeBlack,
    SlideLeft,
    SlideUp,
}

#[derive(Clone, Copy, ValueEnum)]
enum Timing {
    /// 장면마다 --seconds 초
    Fixed,
    /// 음악 길이에 맞춰 균등 분배
    Music,
    /// 가사가 바뀔 때마다 사진 전환 (빈 구간 없음)
    Lyrics,
    /// 박자에 맞춰 전환 (--beats 박마다)
    Beats,
}

#[derive(clap::Args)]
struct QuickArgs {
    /// 사진 파일 또는 사진이 든 폴더 (파일명 순서: 1, 2, 10)
    #[arg(required = true)]
    images: Vec<PathBuf>,
    #[arg(short, long)]
    music: Option<PathBuf>,
    /// SRT/VTT 가사
    #[arg(short, long)]
    lyrics: Option<PathBuf>,
    #[arg(short, long)]
    output: PathBuf,
    /// 출력 크기, 예: 1920x1080, 1080x1920
    #[arg(long, default_value = "1920x1080")]
    size: String,
    #[arg(long, default_value_t = 30)]
    fps: u32,
    /// 한 화면에 넣을 사진 배치
    #[arg(long, value_enum, default_value_t = TemplateArg::Single)]
    template: TemplateArg,
    /// 장면 길이를 정하는 방식 (기본: 가사 > 음악 > 고정 순으로 자동)
    #[arg(long, value_enum)]
    timing: Option<Timing>,
    #[arg(long, default_value_t = 3.0)]
    seconds: f64,
    /// --timing beats일 때 장면당 박자 수
    #[arg(long, default_value_t = 4)]
    beats: u32,
    #[arg(long, value_enum, default_value_t = TransitionArg::Crossfade)]
    transition: TransitionArg,
    /// 칸 사이 간격 (짧은 변 대비 %)
    #[arg(long, default_value_t = 0.0)]
    gap: f32,
    /// 자동 줌·팬 끄기
    #[arg(long)]
    no_motion: bool,
    /// 장면 위에 올릴 투명 PNG 캐릭터 (여러 번 지정 가능, 박자에 맞춰 통통 튐)
    #[arg(long)]
    character: Vec<PathBuf>,
    /// 만든 프로젝트를 .mvproj로도 저장
    #[arg(long)]
    save: Option<PathBuf>,
}

fn collect_images(inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for input in inputs {
        if input.is_dir() {
            let mut found = Vec::new();
            walk(input, &mut found)?;
            found.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
            out.extend(found);
        } else if mv_media::is_image_file(input) {
            out.push(input.clone());
        } else {
            bail!("사진 파일이 아닙니다: {}", input.display());
        }
    }
    if out.is_empty() {
        bail!("사진을 찾지 못했습니다.");
    }
    Ok(out)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(&path, out)?;
        } else if mv_media::is_image_file(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn absolute(p: &Path) -> String {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().into_owned()
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn quick(args: QuickArgs) -> Result<()> {
    let (w, h) = args
        .size
        .split_once('x')
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .filter(|&(w, h)| (16..=8192).contains(&w) && (16..=8192).contains(&h))
        .context("--size는 1920x1080 형식으로 입력하세요")?;
    let mut p = Project::new(w, h);
    p.settings.fps = args.fps;
    p.settings.default_scene_ms = (args.seconds * 1000.0).round().max(100.0) as u64;
    p.settings.cell_gap = args.gap / 100.0;
    let kind = match args.transition {
        TransitionArg::None => TransitionKind::None,
        TransitionArg::Crossfade => TransitionKind::Crossfade,
        TransitionArg::FadeBlack => TransitionKind::FadeBlack,
        TransitionArg::SlideLeft => TransitionKind::SlideLeft,
        TransitionArg::SlideUp => TransitionKind::SlideUp,
    };
    p.settings.default_transition = Transition { kind, duration_ms: if kind == TransitionKind::None { 0 } else { 400 } };
    if args.no_motion {
        p.settings.motion_amount = 0.0;
    }

    let images = collect_images(&args.images)?;
    let ids: Vec<_> = images.iter().map(|i| p.add_media(&file_name(i), &absolute(i), MediaKind::Image, None)).collect();
    p.insert_images(0, &ids, args.template.into());
    println!("사진 {}장 → 장면 {}개", ids.len(), p.scenes.len());

    let mut audio = None;
    if let Some(music) = &args.music {
        let ffmpeg = mv_media::find_ffmpeg()?;
        let data = mv_media::decode_audio(&ffmpeg, music)?;
        let id = p.add_media(&file_name(music), &absolute(music), MediaKind::Audio, Some(data.duration_ms()));
        p.set_audio(id);
        println!("음악: {} ({})", file_name(music), srt::format_time(data.duration_ms()));
        audio = Some(data);
    }
    if let Some(lyrics) = &args.lyrics {
        p.lyrics = srt::parse_srt(&mv_media::read_text_file(lyrics)?)?;
        println!("가사: {}줄", p.lyrics.len());
    }

    let timing = args.timing.unwrap_or(if !p.lyrics.is_empty() {
        Timing::Lyrics
    } else if audio.is_some() {
        Timing::Music
    } else {
        Timing::Fixed
    });
    match timing {
        Timing::Fixed => {}
        Timing::Music => {
            if !p.fit_to_audio() {
                bail!("--timing music에는 --music이 필요합니다.");
            }
        }
        Timing::Lyrics => {
            if p.lyrics.is_empty() {
                bail!("--timing lyrics에는 --lyrics가 필요합니다.");
            }
            let r = p.sync_to_lyrics(0);
            println!(
                "가사 맞춤: {}장면 동기화{}",
                r.synced,
                if r.lyrics_left > 0 {
                    format!(", 사진이 모자라 가사 {}줄은 마지막 사진으로 표시", r.lyrics_left)
                } else {
                    String::new()
                }
            );
        }
        Timing::Beats => {
            let data = audio.as_ref().context("--timing beats에는 --music이 필요합니다.")?;
            let (bpm, offset_ms) = mv_media::detect_bpm(data).context("박자를 찾지 못했습니다.")?;
            println!("BPM {bpm:.1}, 첫 박자 {}", srt::format_time(offset_ms));
            p.beat = Some(mv_core::Beat { bpm, offset_ms, in_file: false });
            p.sync_to_beats(args.beats);
        }
    }
    if !args.character.is_empty() {
        if p.beat.is_none()
            && let Some((bpm, offset_ms)) = audio.as_ref().and_then(mv_media::detect_bpm)
        {
            println!("BPM {bpm:.1} (캐릭터 박자)");
            p.beat = Some(mv_core::Beat { bpm, offset_ms, in_file: false });
        }
        let total = p.total_ms();
        let n = args.character.len();
        for (i, c) in args.character.iter().enumerate() {
            if !mv_media::is_image_file(c) {
                bail!("캐릭터 그림이 아닙니다: {}", c.display());
            }
            let id = p.add_media(&file_name(c), &absolute(c), MediaKind::Image, None);
            let o = p.add_overlay(id, 0, total);
            let k = p.overlay_index(o).unwrap();
            p.overlays[k].x = (i as f32 + 1.0) / (n as f32 + 1.0);
            p.overlays[k].size = if n > 1 { 0.45 } else { 0.55 };
        }
    }
    println!("영상 길이: {}", srt::format_time(p.total_ms()));

    if let Some(path) = &args.save {
        mv_core::io::save(&p, path)?;
        println!("프로젝트 저장: {}", path.display());
    }
    run_export(&p, &args.output)
}

fn run_export(p: &Project, output: &Path) -> Result<()> {
    let cancel = AtomicBool::new(false);
    let mut last = 0;
    let encoder = export(
        p,
        &ExportOptions { output: output.to_path_buf(), ffmpeg: None, quality: Default::default(), size: None, fps: None },
        &cancel,
        |pr| {
            let pct = pr.frame * 100 / pr.total.max(1);
            if pct >= last + 10 || pr.frame == pr.total {
                last = pct;
                println!("  {pct:>3}%  {}/{} 프레임  {:.1}초", pr.frame, pr.total, pr.elapsed_s);
            }
        },
    )?;
    println!("완료: {} ({encoder})", output.display());
    Ok(())
}

fn main() -> Result<()> {
    mv_render::set_fallback_decoder(mv_media::decode_image_with_ffmpeg);
    match Cli::parse().command {
        Cmd::Quick(args) => quick(args),
        Cmd::Render { project, output } => run_export(&mv_core::io::load(&project)?, &output),
        Cmd::Frame { project, at, output } => {
            save_frame_png(&mv_core::io::load(&project)?, (at * 1000.0) as u64, &output)?;
            println!("저장: {}", output.display());
            Ok(())
        }
        Cmd::Bpm { music } => {
            let data = mv_media::decode_audio(&mv_media::find_ffmpeg()?, &music)?;
            match mv_media::detect_bpm(&data) {
                Some((bpm, off)) => println!("BPM {bpm:.1}, 첫 박자 {}", srt::format_time(off)),
                None => println!("박자를 찾지 못했습니다."),
            }
            Ok(())
        }
    }
}

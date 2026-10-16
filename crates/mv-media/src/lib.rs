//! Media helpers built on the ffmpeg command-line tool: finding it, decoding
//! music into samples, waveforms and tempo detection.

mod beat;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub use beat::detect_bpm;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("ffmpeg를 찾을 수 없습니다. 프로그램 폴더에 ffmpeg 실행 파일을 넣거나 MVTOOL_FFMPEG 환경 변수로 위치를 알려 주세요.")]
    FfmpegMissing,
    #[error("ffmpeg 오류: {0}")]
    Ffmpeg(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Hides the console window ffmpeg would otherwise open on Windows.
pub fn command(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn works(path: &Path) -> bool {
    command(path).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Looks for ffmpeg: `MVTOOL_FFMPEG`, next to the program, then on `PATH`.
pub fn find_ffmpeg() -> Result<PathBuf, MediaError> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut candidates = Vec::new();
    if let Some(p) = std::env::var_os("MVTOOL_FFMPEG") {
        candidates.push(PathBuf::from(p));
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        candidates.push(dir.join(name));
        candidates.push(dir.join("ffmpeg").join("bin").join(name));
    }
    candidates.push(PathBuf::from(name));
    candidates.into_iter().find(|c| works(c)).ok_or(MediaError::FfmpegMissing)
}

/// Decoded music: interleaved stereo f32 samples.
#[derive(Clone)]
pub struct AudioData {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

pub const SAMPLE_RATE: u32 = 48_000;

impl AudioData {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels as usize
    }

    pub fn duration_ms(&self) -> u64 {
        self.frames() as u64 * 1000 / self.sample_rate as u64
    }

    /// Loudest absolute sample per `bucket_ms` window, for drawing a waveform.
    pub fn peaks(&self, bucket_ms: u64) -> Vec<f32> {
        let per = (self.sample_rate as u64 * bucket_ms / 1000).max(1) as usize * self.channels as usize;
        self.samples.chunks(per).map(|c| c.iter().fold(0.0f32, |m, s| m.max(s.abs()))).collect()
    }
}

/// Decodes any audio file ffmpeg understands to 48 kHz stereo.
pub fn decode_audio(ffmpeg: &Path, path: &Path) -> Result<AudioData, MediaError> {
    let mut child = command(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-vn", "-f", "f32le", "-ac", "2", "-ar", &SAMPLE_RATE.to_string(), "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stderr = child.stderr.take().expect("piped");
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        stderr.read_to_string(&mut s).ok();
        s
    });
    let mut bytes = Vec::new();
    child.stdout.take().expect("piped").read_to_end(&mut bytes)?;
    let status = child.wait()?;
    let err = err_thread.join().unwrap_or_default();
    if !status.success() || bytes.is_empty() {
        return Err(MediaError::Ffmpeg(format!("{}: {}", path.display(), err.trim())));
    }
    let samples = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    Ok(AudioData { sample_rate: SAMPLE_RATE, channels: 2, samples })
}

pub fn is_audio_file(path: &Path) -> bool {
    has_ext(path, &["mp3", "wav", "flac", "m4a", "aac", "ogg", "oga", "opus", "wma", "aif", "aiff"])
}

pub fn is_image_file(path: &Path) -> bool {
    has_ext(path, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "heic", "heif", "avif", "tif", "tiff"])
}

/// Converts a picture to PNG bytes with ffmpeg, for formats the built-in decoders
/// don't read (iPhone HEIC, AVIF, TIFF). Returns `None` if ffmpeg can't either.
pub fn decode_image_with_ffmpeg(path: &Path) -> Option<Vec<u8>> {
    static FFMPEG: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let ffmpeg = FFMPEG.get_or_init(|| find_ffmpeg().ok()).as_ref()?;
    let out = command(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "pipe:1"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

pub fn is_lyrics_file(path: &Path) -> bool {
    has_ext(path, &["srt", "vtt"])
}

fn has_ext(path: &Path, list: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| list.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Reads a lyrics file in UTF-8, UTF-16 (with BOM) or legacy Korean (EUC-KR / CP949).
pub fn read_text_file(path: &Path) -> Result<String, MediaError> {
    Ok(decode_text(&std::fs::read(path)?))
}

pub fn decode_text(bytes: &[u8]) -> String {
    if let Some((enc, bom)) = encoding_rs::Encoding::for_bom(bytes) {
        return enc.decode_without_bom_handling(&bytes[bom..]).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        // encoding_rs's EUC-KR is the Windows CP949 superset most Korean tools write.
        Err(_) => encoding_rs::EUC_KR.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ffmpeg_converts_pictures_it_can_read() {
        let Ok(ffmpeg) = super::find_ffmpeg() else { return };
        let path = std::env::temp_dir().join(format!("mvmedia-{}.tiff", std::process::id()));
        let ok = super::command(&ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=8x4", "-frames:v", "1"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return;
        }
        let png = super::decode_image_with_ffmpeg(&path).expect("png bytes");
        assert_eq!(&png[1..4], b"PNG");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn decodes_korean_encodings() {
        let text = "1\n00:00:01,000 --> 00:00:02,000\n안녕 똠방각하\n";
        let (cp949, _, _) = encoding_rs::EUC_KR.encode(text);
        assert_eq!(super::decode_text(&cp949), text);
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(super::decode_text(&utf16), text);
        assert_eq!(super::decode_text(format!("\u{feff}{text}").as_bytes()), text);
    }
}

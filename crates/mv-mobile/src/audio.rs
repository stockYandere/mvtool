//! Music without ffmpeg: decoding with symphonia, and the export soundtrack
//! (trim, delay, fades, volume) mixed in Rust so every phone gets the same result.

use std::fs::File;
use std::path::Path;

use mv_core::Project;
use mv_media::AudioData;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Decodes a music file to interleaved stereo f32 at the file's own sample rate.
pub fn decode(path: &Path) -> Result<AudioData, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("지원하지 않는 음악 형식입니다: {e}"))?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("음악 트랙이 없습니다")?;
    let track_id = track.id;
    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(|e| format!("디코더 오류: {e}"))?;
    let mut rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let mut samples: Vec<f32> = Vec::new();
    let mut buf: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("음악을 읽는 중 오류: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A damaged frame: skip it, like players do.
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(format!("음악을 읽는 중 오류: {e}")),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        let b = buf.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if b.capacity() < decoded.capacity() * spec.channels.count() {
            *b = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        b.copy_interleaved_ref(decoded);
        let ch = spec.channels.count().max(1);
        for frame in b.samples().chunks_exact(ch) {
            let (l, r) = if ch == 1 { (frame[0], frame[0]) } else { (frame[0], frame[1]) };
            samples.push(l);
            samples.push(r);
        }
    }
    if samples.is_empty() {
        return Err("음악에서 소리를 찾지 못했습니다".into());
    }
    Ok(AudioData { sample_rate: rate, channels: 2, samples })
}

/// The soundtrack of the exported video, as 16-bit stereo PCM at the music's
/// sample rate: the same chain as the desktop export (trim, fade in, delay,
/// volume, fade out at the end of the video, silence after).
pub struct Mixdown<'a> {
    audio: &'a AudioData,
    /// The kept pieces of the song in play order: (offset from `start`, source frame, length).
    parts: Vec<(usize, usize, usize)>,
    /// Timeline frame where it starts and ends.
    start: usize,
    end: usize,
    total: usize,
    fade_in: usize,
    fade_out: usize,
    volume: f32,
}

impl<'a> Mixdown<'a> {
    pub fn new(project: &Project, audio: &'a AudioData) -> Option<Self> {
        let track = project.audio.as_ref()?;
        let (start_ms, end_ms) = project.audio_range()?;
        let rate = audio.sample_rate as u64;
        let frames = |ms: u64| (ms * rate / 1000) as usize;
        let mut at = 0;
        let parts = project
            .audio_parts()
            .iter()
            .map(|p| {
                let part = (at, frames(p.start_ms), frames(p.len()));
                at += part.2;
                part
            })
            .collect();
        let total_ms = project.total_ms();
        let end_ms = end_ms.min(total_ms);
        Some(Mixdown {
            audio,
            parts,
            start: frames(start_ms),
            end: frames(end_ms),
            total: frames(total_ms),
            fade_in: frames(track.fade_in_ms),
            fade_out: frames(track.fade_out_ms.min(end_ms)),
            volume: track.volume.max(0.0),
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.audio.sample_rate
    }

    /// Length of the soundtrack in frames (the whole video).
    pub fn frames(&self) -> usize {
        self.total
    }

    fn gain(&self, f: usize) -> f32 {
        if f < self.start || f >= self.end {
            return 0.0;
        }
        let mut g = self.volume;
        let since = f - self.start;
        if self.fade_in > 0 && since < self.fade_in {
            g *= since as f32 / self.fade_in as f32;
        }
        let left = self.end - f;
        if self.fade_out > 0 && left < self.fade_out {
            g *= left as f32 / self.fade_out as f32;
        }
        // A 10 ms dip at each cut so joined pieces don't click.
        let join = (self.audio.sample_rate as usize / 100).max(1);
        if let Some(d) = self.parts.iter().skip(1).map(|p| since.abs_diff(p.0)).min()
            && d < join
        {
            g *= d as f32 / join as f32;
        }
        g
    }

    /// The source frame playing at timeline frame `f` (inside the music).
    fn source(&self, f: usize) -> Option<usize> {
        let off = f.checked_sub(self.start)?;
        let i = self.parts.partition_point(|p| p.0 <= off).checked_sub(1)?;
        let (at, src, len) = self.parts[i];
        (off < at + len).then(|| src + off - at)
    }

    /// Writes frames from `first` on as little-endian i16 pairs; returns how many frames were written.
    pub fn fill(&self, first: usize, out: &mut [u8]) -> usize {
        let n = (out.len() / 4).min(self.total.saturating_sub(first));
        for (i, chunk) in out.chunks_exact_mut(4).take(n).enumerate() {
            let f = first + i;
            let g = self.gain(f);
            let (l, r) = if let Some(src) = self.source(f).filter(|_| g > 0.0) {
                let src = src * 2;
                let s = &self.audio.samples;
                (s.get(src).copied().unwrap_or(0.0) * g, s.get(src + 1).copied().unwrap_or(0.0) * g)
            } else {
                (0.0, 0.0)
            };
            let to_i16 = |v: f32| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes();
            chunk[..2].copy_from_slice(&to_i16(l));
            chunk[2..].copy_from_slice(&to_i16(r));
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mv_core::{AudioTrack, MediaKind, Template};

    fn tone(rate: u32, secs: u32) -> AudioData {
        let n = (rate * secs) as usize;
        AudioData { sample_rate: rate, channels: 2, samples: (0..n).flat_map(|_| [0.5, -0.5]).collect() }
    }

    fn sample(m: &Mixdown, f: usize) -> (i16, i16) {
        let mut b = [0u8; 4];
        m.fill(f, &mut b);
        (i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]]))
    }

    #[test]
    fn mixdown_delays_trims_and_fades() {
        let mut p = Project::new(100, 100);
        let img = p.add_media("a", "/a.png", MediaKind::Image, None);
        p.insert_images(0, &[img, img], Template::Single);
        p.spread_evenly(4000);
        let song = p.add_media("s", "/s.mp3", MediaKind::Audio, Some(10_000));
        p.audio =
            Some(AudioTrack { media: song, source_start_ms: 1000, timeline_start_ms: 1000, fade_out_ms: 1000, ..AudioTrack::default() });
        let audio = tone(1000, 10);
        let m = Mixdown::new(&p, &audio).unwrap();
        assert_eq!(m.frames(), 4000);
        assert_eq!(sample(&m, 500), (0, 0), "silent before the music starts");
        assert_eq!(sample(&m, 1500), (16384, -16384));
        let fading = sample(&m, 3500);
        assert!(fading.0 > 7000 && fading.0 < 9000, "half way through the fade: {fading:?}");
        let mut tail = [1u8; 400];
        assert_eq!(m.fill(3950, &mut tail), 50, "stops at the end of the video");
    }

    #[test]
    fn mixdown_follows_cut_parts() {
        let mut p = Project::new(100, 100);
        let img = p.add_media("a", "/a.png", MediaKind::Image, None);
        p.insert_images(0, &[img], Template::Single);
        p.set_scene_duration(0, 3000);
        let song = p.add_media("s", "/s.mp3", MediaKind::Audio, Some(4000));
        p.audio = Some(AudioTrack { media: song, fade_out_ms: 0, ..AudioTrack::default() });
        p.split_audio(1000);
        p.split_audio(2000);
        p.remove_audio_part(1);
        // A song whose sample value is its own second (0.0, 0.1, 0.2, 0.3).
        let rate = 1000;
        let audio = AudioData { sample_rate: rate, channels: 2, samples: (0..4000).flat_map(|i| [(i / 1000) as f32 / 10.0; 2]).collect() };
        let m = Mixdown::new(&p, &audio).unwrap();
        let at = |f: usize| sample(&m, f).0;
        assert_eq!(at(500), 0);
        assert_eq!(at(1500), (0.2f32 * 32767.0).round() as i16, "second 1-2 was cut, so 2 s plays at 1 s");
        assert!(at(1000) < at(1500), "softened at the join");
    }

    #[test]
    fn decodes_a_wav_file() {
        let dir = std::env::temp_dir().join("mv-mobile-wav-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.wav");
        let rate = 8000u32;
        let data: Vec<u8> = (0..rate).flat_map(|i| (((i % 20) as i16 - 10) * 1000).to_le_bytes()).collect();
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(&data);
        std::fs::write(&path, wav).unwrap();
        let audio = decode(&path).unwrap();
        assert_eq!(audio.sample_rate, rate);
        assert_eq!(audio.frames(), rate as usize, "mono becomes stereo");
        assert_eq!(audio.duration_ms(), 1000);
    }
}

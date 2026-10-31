//! Music playback during preview. The video clock is wall time from when play
//! started; the music is started at the matching sample.

use std::num::NonZero;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mv_core::Project;
use mv_media::AudioData;
use rodio::{MixerDeviceSink, Player, Source};

/// Plays a slice of decoded music without copying it.
struct Slice {
    data: Arc<AudioData>,
    pos: usize,
    end: usize,
    silence: usize,
}

impl Iterator for Slice {
    type Item = rodio::Sample;
    fn next(&mut self) -> Option<Self::Item> {
        if self.silence > 0 {
            self.silence -= 1;
            return Some(0.0);
        }
        if self.pos >= self.end {
            return None;
        }
        self.pos += 1;
        Some(self.data.samples[self.pos - 1])
    }
}

impl Source for Slice {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        NonZero::new(self.data.channels).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        NonZero::new(self.data.sample_rate).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub struct Playback {
    sink: Option<MixerDeviceSink>,
    player: Option<Player>,
    started: Option<(Instant, u64)>,
}

impl Playback {
    pub fn new() -> Self {
        // No audio device is not fatal: preview still plays silently.
        let sink = rodio::DeviceSinkBuilder::open_default_sink().ok().map(|mut s| {
            s.log_on_drop(false);
            s
        });
        Playback { sink, player: None, started: None }
    }

    pub fn is_playing(&self) -> bool {
        self.started.is_some()
    }

    /// Current playhead while playing.
    pub fn position(&self) -> Option<u64> {
        self.started.map(|(at, from)| from + at.elapsed().as_millis() as u64)
    }

    pub fn play(&mut self, project: &Project, audio: Option<&Arc<AudioData>>, from_ms: u64) {
        self.stop();
        if let (Some(sink), Some(data), Some(track)) = (&self.sink, audio, project.audio.as_ref())
            && let Some((start, end)) = project.audio_range()
        {
            let ch = data.channels as usize;
            let rate = data.sample_rate as u64;
            let to_frames = |ms: u64| (ms * rate / 1000) as usize * ch;
            let (mut silence, mut skip) = if from_ms < start { (to_frames(start - from_ms), 0) } else { (0, from_ms - start) };
            if from_ms < end {
                // The kept parts of the song back to back (cut-out parts are skipped).
                let player = Player::connect_new(sink.mixer());
                player.set_volume(track.volume);
                for part in project.audio_parts() {
                    if skip >= part.len() {
                        skip -= part.len();
                        continue;
                    }
                    let pos = to_frames(part.start_ms + skip).min(data.samples.len());
                    let stop = to_frames(part.end_ms).min(data.samples.len());
                    if pos < stop {
                        player.append(Slice { data: data.clone(), pos, end: stop, silence });
                    }
                    (silence, skip) = (0, 0);
                }
                self.player = Some(player);
            }
        }
        self.started = Some((Instant::now(), from_ms));
    }

    pub fn stop(&mut self) {
        if let Some(p) = self.player.take() {
            p.stop();
        }
        self.started = None;
    }
}

//! Where the beats fall on the timeline. A beat measured inside the music file
//! (`Beat::in_file`) follows the music when it is moved, trimmed or has parts
//! cut out: every kept part carries its own stretch of the grid.

use crate::model::{MIN_SCENE_MS, Project};

impl Project {
    /// The stretches of the timeline with one even beat grid each, as
    /// `(from, to, music time at from)` in ms: the music's parts, the first
    /// reaching back to 0 and the last running on after the music ends.
    fn beat_stretches(&self) -> Vec<(f64, f64, f64)> {
        let whole = vec![(0.0, f64::INFINITY, 0.0)];
        let (Some(_), Some((start, _))) = (self.beat.filter(|b| b.in_file), self.audio_range()) else { return whole };
        let parts = self.audio_parts();
        if parts.is_empty() {
            return whole;
        }
        let mut out = Vec::with_capacity(parts.len());
        let mut at = start as f64;
        for (i, p) in parts.iter().enumerate() {
            let (mut from, mut source) = (at, p.start_ms as f64);
            at += p.len() as f64;
            if i == 0 {
                source -= from;
                from = 0.0;
            }
            out.push((from, if i + 1 == parts.len() { f64::INFINITY } else { at }, source));
        }
        out
    }

    /// How far into a beat timeline time `t_ms` is, 0 – 1. `None` without a
    /// usable beat or before the first one.
    pub fn beat_phase(&self, t_ms: u64) -> Option<f64> {
        let beat = self.beat.filter(|b| b.bpm > 0.0)?;
        let per_ms = beat.bpm as f64 / 60_000.0;
        if !beat.in_file {
            return (t_ms >= beat.offset_ms).then(|| ((t_ms - beat.offset_ms) as f64 * per_ms).fract());
        }
        if self.audio_range().is_some_and(|(start, _)| t_ms < start) {
            return None;
        }
        let t = t_ms as f64;
        let (from, _, source) = self.beat_stretches().into_iter().rfind(|s| s.0 <= t)?;
        Some(((source + t - from - beat.offset_ms as f64) * per_ms).rem_euclid(1.0))
    }

    /// The first `count` beat times on the timeline, in ms. Where two parts of
    /// the music join, a beat closer than half a beat to the one before is left out.
    pub fn beat_times(&self, count: usize) -> Vec<f64> {
        let Some(beat) = self.beat.filter(|b| b.bpm > 0.0 && b.bpm.is_finite()) else { return Vec::new() };
        let period = 60_000.0 / beat.bpm as f64;
        let offset = beat.offset_ms as f64;
        let mut out: Vec<f64> = Vec::with_capacity(count);
        for (from, to, source) in self.beat_stretches() {
            // First beat of the grid at or after the start of this stretch.
            let mut k = ((source - offset) / period).ceil();
            loop {
                let t = from + offset + k * period - source;
                if t >= to || out.len() >= count {
                    break;
                }
                if out.last().is_none_or(|last| t - last >= period / 2.0) {
                    out.push(t);
                }
                k += 1.0;
            }
        }
        out
    }

    /// Cuts on the beat: every scene lasts `beats_per_scene` beats, the first one
    /// also covers the time before the first beat.
    pub fn sync_to_beats(&mut self, beats_per_scene: u32) -> bool {
        if beats_per_scene == 0 || self.scenes.is_empty() {
            return false;
        }
        let per = beats_per_scene as usize;
        let beats = self.beat_times(self.scenes.len() * per + 1);
        if beats.len() <= self.scenes.len() * per {
            return false;
        }
        let mut prev = 0u64;
        for (i, s) in self.scenes.iter_mut().enumerate() {
            let next = beats[(i + 1) * per].round() as u64;
            s.duration_ms = next.saturating_sub(prev).max(MIN_SCENE_MS);
            prev += s.duration_ms;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::{AudioTrack, Beat, MediaKind, Project, Template};

    /// A 60 s song at 120 BPM whose first beat is 100 ms into the file.
    fn song() -> Project {
        let mut p = Project::new(100, 100);
        let ids: Vec<u32> = (0..4).map(|i| p.add_media(&format!("{i}"), &format!("/{i}.jpg"), MediaKind::Image, None)).collect();
        p.insert_images(0, &ids, Template::Single);
        let id = p.add_media("s", "/s.mp3", MediaKind::Audio, Some(60_000));
        p.audio = Some(AudioTrack { media: id, ..AudioTrack::default() });
        p.beat = Some(Beat { bpm: 120.0, offset_ms: 100, in_file: true });
        p
    }

    fn cuts(p: &Project) -> Vec<u64> {
        (1..=p.scenes.len()).map(|i| p.scene_start_ms(i)).collect()
    }

    #[test]
    fn untouched_music_is_the_plain_grid() {
        let mut p = song();
        assert_eq!(p.beat_times(3), [100.0, 600.0, 1100.0]);
        assert!(p.sync_to_beats(4));
        assert_eq!(cuts(&p), [2100, 4100, 6100, 8100]);
        assert_eq!(p.beat_phase(50), Some(0.9));
        assert_eq!(p.beat_phase(350), Some(0.5));
    }

    #[test]
    fn beats_follow_a_new_start_point_and_a_moved_song() {
        let mut p = song();
        // Start the song 10.25 s in: its beats (…, 10.1, 10.6, …) land 150 ms earlier.
        assert!(p.trim_audio(true, 10_250));
        p.audio.as_mut().unwrap().timeline_start_ms = 0;
        assert_eq!(p.beat_times(2), [350.0, 850.0]);
        // Then move the music 1 s later on the timeline.
        p.audio.as_mut().unwrap().timeline_start_ms = 1000;
        assert_eq!(p.beat_times(4), [350.0, 850.0, 1350.0, 1850.0], "the grid reaches back before the music");
        assert_eq!(p.beat_phase(500), None, "no beat before the music starts");
        assert_eq!(p.beat_phase(1350), Some(0.0));
    }

    #[test]
    fn a_cut_shifts_the_beats_after_it() {
        let mut p = song();
        // Drop 2.0 – 2.3 s of the song: everything after comes 300 ms earlier.
        assert!(p.split_audio(2000));
        assert!(p.split_audio(2300));
        assert!(p.remove_audio_part(1));
        let beats = p.beat_times(7);
        assert_eq!(beats[..4], [100.0, 600.0, 1100.0, 1600.0]);
        // 2.6 s of the file now plays at 2.3 s; the 2.1 s beat was cut away.
        assert_eq!(beats[4..], [2300.0, 2800.0, 3300.0]);
        assert_eq!(p.beat_phase(2300), Some(0.0));
    }

    #[test]
    fn timeline_beats_stay_as_they_were() {
        let mut p = song();
        p.beat = Some(Beat { bpm: 120.0, offset_ms: 250, in_file: false });
        p.audio.as_mut().unwrap().timeline_start_ms = 700;
        assert!(p.sync_to_beats(4));
        assert_eq!(cuts(&p), [2250, 4250, 6250, 8250]);
        assert_eq!(p.beat_phase(100), None);
    }
}

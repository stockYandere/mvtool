//! Cutting the music: split it at a time, drop a piece (the rest closes up),
//! trim either end. Pieces are kept in [`AudioTrack::parts`].

use crate::model::{AudioPart, MIN_SCENE_MS, MediaId, Project};

impl Project {
    /// Turns the legacy start/length window into explicit parts.
    fn audio_parts_mut(&mut self) -> Option<&mut Vec<AudioPart>> {
        let parts = self.audio_parts();
        if parts.is_empty() {
            return None;
        }
        let a = self.audio.as_mut()?;
        a.source_start_ms = parts[0].start_ms;
        a.length_ms = None;
        a.parts = parts;
        Some(&mut a.parts)
    }

    /// Splits the music at timeline time `t` into two parts. False outside the music
    /// or too close to a cut.
    pub fn split_audio(&mut self, t: u64) -> bool {
        let Some((i, src)) = self.audio_source_at(t) else { return false };
        let Some(parts) = self.audio_parts_mut() else { return false };
        let p = parts[i];
        if src < p.start_ms + MIN_SCENE_MS || src + MIN_SCENE_MS > p.end_ms {
            return false;
        }
        parts[i].end_ms = src;
        parts.insert(i + 1, AudioPart { start_ms: src, end_ms: p.end_ms });
        true
    }

    /// Removes part `index`; the parts after it move up so the music has no hole.
    /// The last remaining part can't be removed (remove the music instead).
    pub fn remove_audio_part(&mut self, index: usize) -> bool {
        let Some(parts) = self.audio_parts_mut() else { return false };
        if parts.len() < 2 || index >= parts.len() {
            return false;
        }
        parts.remove(index);
        true
    }

    /// Moves the start (`start` true) or the end of the music to timeline time `t`,
    /// keeping what plays elsewhere where it is.
    pub fn trim_audio(&mut self, start: bool, t: u64) -> bool {
        let Some((from, to)) = self.audio_range() else { return false };
        let duration = self.audio_track().and_then(|(_, m)| m.duration_ms).unwrap_or(0);
        let Some(parts) = self.audio_parts_mut() else { return false };
        if start {
            let first = parts[0];
            // Earlier than the file allows, or past the end of the first part, is clamped.
            let earliest = from.saturating_sub(first.start_ms);
            let t = t.clamp(earliest, from + first.len().saturating_sub(MIN_SCENE_MS));
            parts[0].start_ms = (first.start_ms + t).saturating_sub(from);
            self.audio.as_mut().unwrap().timeline_start_ms = t;
        } else {
            let last = *parts.last().unwrap();
            let last_from = to - last.len();
            let t = t.clamp(last_from + MIN_SCENE_MS, last_from + duration.saturating_sub(last.start_ms));
            parts.last_mut().unwrap().end_ms = last.start_ms + (t - last_from);
        }
        true
    }

    /// Puts the photos of scenes `from..=to` back into their cells in a new order;
    /// every cell keeps its time and layout, the framing starts fresh. `order`
    /// must hold exactly the photos those cells show now.
    pub fn reorder_photos(&mut self, from: usize, to: usize, order: &[MediaId]) -> bool {
        let to = to.min(self.scenes.len().saturating_sub(1));
        if from > to || self.scenes.is_empty() {
            return false;
        }
        let slots: Vec<(usize, usize)> = (from..=to)
            .flat_map(|s| self.scenes[s].cells.iter().enumerate().filter(|(_, c)| c.media.is_some()).map(move |(k, _)| (s, k)))
            .collect();
        let mut now: Vec<MediaId> = slots.iter().map(|&(s, k)| self.scenes[s].cells[k].media.unwrap()).collect();
        let mut wanted = order.to_vec();
        now.sort_unstable();
        wanted.sort_unstable();
        if now != wanted {
            return false;
        }
        for (&(s, k), &id) in slots.iter().zip(order) {
            let cell = &mut self.scenes[s].cells[k];
            if cell.media != Some(id) {
                *cell = crate::Cell { media: Some(id), fit: cell.fit, motion: cell.motion, ..crate::Cell::default() };
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::{AudioPart, AudioTrack, MediaKind, Project, Template};

    fn song(ms: u64) -> Project {
        let mut p = Project::new(100, 100);
        let id = p.add_media("s", "/s.mp3", MediaKind::Audio, Some(ms));
        p.audio = Some(AudioTrack { media: id, timeline_start_ms: 1000, source_start_ms: 500, ..AudioTrack::default() });
        p
    }

    fn parts(p: &Project) -> Vec<(u64, u64)> {
        p.audio_parts().iter().map(|a| (a.start_ms, a.end_ms)).collect()
    }

    #[test]
    fn split_remove_and_map_time() {
        let mut p = song(10_000);
        assert_eq!(p.audio_range(), Some((1000, 10_500)));
        assert!(p.split_audio(3000));
        assert!(p.split_audio(5000));
        assert_eq!(parts(&p), [(500, 2500), (2500, 4500), (4500, 10_000)]);
        assert!(p.remove_audio_part(1), "drop 2.5 – 4.5 s of the song");
        assert_eq!(p.audio_range(), Some((1000, 8500)), "the rest closes up");
        assert_eq!(p.audio_source_at(2999), Some((0, 2499)));
        assert_eq!(p.audio_source_at(3000), Some((1, 4500)), "after the cut the song continues at 4.5 s");
        assert!(!p.split_audio(500), "outside the music");
        assert!(p.remove_audio_part(0));
        assert!(!p.remove_audio_part(0), "the last part stays");
    }

    #[test]
    fn trim_both_ends() {
        let mut p = song(10_000);
        assert!(p.trim_audio(true, 2000));
        assert_eq!((p.audio.as_ref().unwrap().timeline_start_ms, parts(&p)), (2000, vec![(1500, 10_000)]));
        assert!(p.trim_audio(true, 0), "back out as far as the file starts");
        assert_eq!((p.audio.as_ref().unwrap().timeline_start_ms, parts(&p)), (500, vec![(0, 10_000)]));
        assert!(p.trim_audio(false, 4000));
        assert_eq!(parts(&p), [(0, 3500)]);
        assert!(p.trim_audio(false, 60_000));
        assert_eq!(parts(&p), [(0, 10_000)], "not past the end of the file");
        assert_eq!(p.audio.as_ref().unwrap().parts, vec![AudioPart { start_ms: 0, end_ms: 10_000 }]);
    }

    #[test]
    fn reorder_keeps_slots() {
        let mut p = Project::new(100, 100);
        let ids: Vec<u32> = ["a", "b", "c", "d"].iter().map(|n| p.add_media(n, &format!("/{n}"), MediaKind::Image, None)).collect();
        p.insert_images(0, &ids[..3], Template::Single);
        p.insert_images(3, &ids[3..], Template::Single);
        p.set_scene_duration(1, 700);
        p.scenes[0].cells[0].zoom = 2.0;
        assert!(!p.reorder_photos(0, 3, &[ids[0], ids[1], ids[2]]), "must be the same photos");
        assert!(p.reorder_photos(0, 2, &[ids[2], ids[0], ids[1]]));
        let now: Vec<u32> = p.scenes.iter().map(|s| s.cells[0].media.unwrap()).collect();
        assert_eq!(now, [ids[2], ids[0], ids[1], ids[3]]);
        assert_eq!(p.scenes[1].duration_ms, 700, "times stay with the slots");
        assert_eq!(p.scenes[0].cells[0].zoom, 1.0);
    }
}

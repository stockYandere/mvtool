//! Time queries over the magnetic main track.

use crate::model::{AudioTrack, Lyric, Media, Project};

impl Project {
    /// Length of the video: the scenes, back to back.
    pub fn total_ms(&self) -> u64 {
        self.scenes.iter().map(|s| s.duration_ms).sum()
    }

    pub fn scene_start_ms(&self, index: usize) -> u64 {
        self.scenes[..index.min(self.scenes.len())].iter().map(|s| s.duration_ms).sum()
    }

    /// Scene shown at `t` and the time inside it. Past the end, the last scene's last instant.
    pub fn scene_at(&self, t: u64) -> Option<(usize, u64)> {
        let mut start = 0;
        for (i, s) in self.scenes.iter().enumerate() {
            if t < start + s.duration_ms {
                return Some((i, t - start));
            }
            start += s.duration_ms;
        }
        let last = self.scenes.len().checked_sub(1)?;
        Some((last, self.scenes[last].duration_ms.saturating_sub(1)))
    }

    pub fn lyrics_at(&self, t: u64) -> impl Iterator<Item = &Lyric> {
        self.lyrics.iter().filter(move |l| l.start_ms <= t && t < l.end_ms)
    }

    pub fn audio_track(&self) -> Option<(&AudioTrack, &Media)> {
        let a = self.audio.as_ref()?;
        Some((a, self.media(a.media)?))
    }

    /// Pictures needed to draw any frame between `t0` and `t1`: scenes in that
    /// range (and the one before, for transitions) and overlays showing then.
    pub fn media_between(&self, t0: u64, t1: u64) -> std::collections::HashSet<crate::MediaId> {
        let mut out = std::collections::HashSet::new();
        let mut start = 0;
        for (i, s) in self.scenes.iter().enumerate() {
            let end = start + s.duration_ms;
            if start <= t1 && t0 < end {
                let first = i.saturating_sub(1);
                for scene in &self.scenes[first..=i] {
                    out.extend(scene.cells.iter().filter_map(|c| c.media));
                }
            }
            start = end;
        }
        out.extend(self.overlays.iter().filter(|o| o.text.is_none() && o.start_ms <= t1 && t0 < o.end_ms).map(|o| o.media));
        out
    }

    /// Timeline range `(start, end)` the music covers, if known.
    pub fn audio_range(&self) -> Option<(u64, u64)> {
        let (a, m) = self.audio_track()?;
        let available = m.duration_ms?.saturating_sub(a.source_start_ms);
        let len = a.length_ms.map_or(available, |l| l.min(available));
        Some((a.timeline_start_ms, a.timeline_start_ms + len))
    }
}

#[cfg(test)]
mod tests {
    use crate::model::*;
    use crate::template::Template;

    fn scene(id: u32, ms: u64) -> Scene {
        Scene { id, duration_ms: ms, template: Template::Single, ratio: 0.5, cells: vec![], transition: Transition::default(), look: None }
    }

    #[test]
    fn media_needed_for_a_time_window() {
        let mut p = Project::default();
        let ids: Vec<_> = (0..4).map(|i| p.add_media(&i.to_string(), &format!("/{i}"), MediaKind::Image, None)).collect();
        p.insert_images(0, &ids[..3], Template::Single);
        p.add_overlay(ids[3], 7000, 1000);
        let need = |a, b| {
            let mut v: Vec<_> = p.media_between(a, b).into_iter().collect();
            v.sort();
            v
        };
        assert_eq!(need(0, 100), vec![ids[0]]);
        assert_eq!(need(3500, 3600), vec![ids[0], ids[1]]);
        assert_eq!(need(7500, 7600), vec![ids[1], ids[2], ids[3]]);
    }

    #[test]
    fn scene_lookup() {
        let mut p = Project::default();
        p.scenes = vec![scene(1, 1000), scene(2, 500)];
        assert_eq!(p.total_ms(), 1500);
        assert_eq!(p.scene_at(0), Some((0, 0)));
        assert_eq!(p.scene_at(999), Some((0, 999)));
        assert_eq!(p.scene_at(1000), Some((1, 0)));
        assert_eq!(p.scene_at(5000), Some((1, 499)));
        assert_eq!(p.scene_start_ms(1), 1000);
        assert_eq!(Project::default().scene_at(0), None);
    }
}

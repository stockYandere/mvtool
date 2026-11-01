//! Editing with fixed timing (the MV Pocket way): removing photos leaves an
//! empty slot instead of pulling the rest forward, a cut moves only the two
//! scenes beside it, and lyric lines can be laid out as empty slots that
//! photos then drop into.

use std::ops::Range;

use crate::model::{MIN_SCENE_MS, MediaId, Project, Scene, Transition};
use crate::template::Template;

impl Scene {
    /// A slot with no photo in it (shown as the background colour).
    pub fn is_empty(&self) -> bool {
        self.cells.iter().all(|c| c.media.is_none())
    }
}

impl Project {
    fn empty_slot(&mut self, duration_ms: u64) -> Scene {
        let mut s = self.new_scene(Template::Single, Vec::new());
        s.duration_ms = duration_ms.max(MIN_SCENE_MS);
        s.transition = Transition::default();
        s
    }

    /// Takes the photos out of scenes, leaving empty slots of the same length so
    /// nothing after them moves.
    pub fn clear_scenes(&mut self, indices: &[usize]) {
        for &i in indices {
            if let Some(s) = self.scenes.get_mut(i) {
                s.template = Template::Single;
                s.ratio = Template::Single.default_ratio();
                s.cells = Vec::new();
                s.transition = Transition::default();
                s.look = None;
            }
        }
    }

    /// Moves cut `cut` (between scene `cut - 1` and `cut`) to time `t`: the two
    /// scenes share their combined length, everything else stays. Cut `n` (the
    /// end) only changes the last scene.
    pub fn move_cut(&mut self, cut: usize, t: u64) -> bool {
        let n = self.scenes.len();
        if cut == 0 || cut > n {
            return false;
        }
        let start = self.scene_start_ms(cut - 1);
        if cut == n {
            self.scenes[n - 1].duration_ms = t.saturating_sub(start).max(MIN_SCENE_MS);
            return true;
        }
        let end = start + self.scenes[cut - 1].duration_ms + self.scenes[cut].duration_ms;
        let t = t.clamp(start + MIN_SCENE_MS, end.saturating_sub(MIN_SCENE_MS).max(start + MIN_SCENE_MS));
        self.scenes[cut - 1].duration_ms = t - start;
        self.scenes[cut].duration_ms = (end - t).max(MIN_SCENE_MS);
        true
    }

    /// Fills empty slot `index` with photos, one scene each, sharing its length.
    pub fn fill_gap(&mut self, index: usize, photos: &[MediaId]) -> Range<usize> {
        let Some(gap) = self.scenes.get(index).filter(|s| s.is_empty()) else { return index..index };
        let total = gap.duration_ms;
        let n = photos.len().min((total / MIN_SCENE_MS).max(1) as usize);
        if n == 0 {
            return index..index;
        }
        let transition = gap.transition;
        let mut prev = 0;
        let new: Vec<Scene> = photos[..n]
            .iter()
            .enumerate()
            .map(|(k, &id)| {
                let next = total * (k as u64 + 1) / n as u64;
                let cell = self.new_cell(id);
                let mut s = self.new_scene(Template::Single, vec![cell]);
                s.duration_ms = next - prev;
                prev = next;
                if k == 0 {
                    s.transition = transition;
                }
                s
            })
            .collect();
        self.scenes.splice(index..=index, new);
        index..index + n
    }

    /// Puts photos into the empty slots in order, one each; photos left over
    /// become scenes at the end. Returns how many slots were filled.
    pub fn fill_empty(&mut self, photos: &[MediaId]) -> usize {
        let mut photos = photos.iter().copied();
        let mut filled = 0;
        for i in 0..self.scenes.len() {
            if !self.scenes[i].is_empty() {
                continue;
            }
            let Some(id) = photos.next() else { break };
            let cell = self.new_cell(id);
            let s = &mut self.scenes[i];
            s.template = Template::Single;
            s.cells = vec![cell];
            filled += 1;
        }
        let rest: Vec<MediaId> = photos.collect();
        let at = self.scenes.len();
        self.insert_images(at, &rest, Template::Single);
        filled
    }

    /// Lays out one empty slot per lyric line: a slot lasts until the next line
    /// starts (the first also covers the intro, the last runs to the end of the
    /// song). Only for a project without photos on the track; returns the slot count.
    pub fn lyric_slots(&mut self) -> usize {
        if self.lyrics.is_empty() || self.scenes.iter().any(|s| !s.is_empty()) {
            return 0;
        }
        let mut bounds: Vec<u64> = std::iter::once(0).chain(self.lyrics.iter().skip(1).map(|l| l.start_ms)).collect();
        let lyric_end = self.lyrics.iter().map(|l| l.end_ms).max().unwrap_or(0);
        bounds.push(self.audio_range().map_or(lyric_end, |(_, e)| e.max(lyric_end)));
        for i in 1..bounds.len() {
            bounds[i] = bounds[i].max(bounds[i - 1] + MIN_SCENE_MS);
        }
        self.scenes.clear();
        for w in bounds.windows(2) {
            let slot = self.empty_slot(w[1] - w[0]);
            self.scenes.push(slot);
        }
        self.scenes.len()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Lyric, MediaKind, Project, Template};

    fn photos(p: &mut Project, n: usize) -> Vec<u32> {
        (0..n).map(|i| p.add_media(&format!("{i}"), &format!("/{i}.jpg"), MediaKind::Image, None)).collect()
    }

    fn durations(p: &Project) -> Vec<u64> {
        p.scenes.iter().map(|s| s.duration_ms).collect()
    }

    #[test]
    fn clearing_keeps_time_and_a_cut_moves_two_scenes() {
        let mut p = Project::new(100, 100);
        let ids = photos(&mut p, 3);
        p.insert_images(0, &ids, Template::Single);
        p.clear_scenes(&[1]);
        assert!(p.scenes[1].is_empty());
        assert_eq!(durations(&p), [3000, 3000, 3000], "nothing moved");
        assert!(p.move_cut(1, 4000));
        assert_eq!(durations(&p), [4000, 2000, 3000], "the next scene gave its time");
        assert!(p.move_cut(2, 100_000));
        assert_eq!(durations(&p), [4000, 4900, 100], "clamped inside the pair");
        assert!(p.move_cut(3, 10_000));
        assert_eq!(durations(&p), [4000, 4900, 1100], "the end just changes the last one");
        assert!(!p.move_cut(0, 10));
    }

    #[test]
    fn lyric_slots_then_photos_drop_in() {
        let mut p = Project::new(100, 100);
        p.lyrics = vec![
            Lyric { start_ms: 2000, end_ms: 4000, text: "a".into() },
            Lyric { start_ms: 5000, end_ms: 7000, text: "b".into() },
            Lyric { start_ms: 8000, end_ms: 9500, text: "c".into() },
        ];
        assert_eq!(p.lyric_slots(), 3);
        assert_eq!(durations(&p), [5000, 3000, 1500], "until the next line; the first covers the intro");
        let ids = photos(&mut p, 2);
        assert_eq!(p.fill_empty(&ids), 2);
        assert!(!p.scenes[0].is_empty() && !p.scenes[1].is_empty() && p.scenes[2].is_empty(), "one slot left");
        let more = photos(&mut p, 3);
        assert_eq!(p.fill_gap(2, &more[1..]), 2..4);
        assert_eq!(durations(&p), [5000, 3000, 750, 750], "the gap's time shared");
        assert_eq!(p.lyric_slots(), 0, "never over photos");
    }
}

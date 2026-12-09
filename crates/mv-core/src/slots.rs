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

    /// Replace a time interval without moving any material outside it.
    fn replace_timed_slot(&mut self, start: u64, end: u64, scene: Scene) {
        let old = std::mem::take(&mut self.scenes);
        let mut at = 0;
        let mut inserted = false;
        for s in old {
            let next = at + s.duration_ms;
            if at < start {
                let mut left = s.clone();
                left.duration_ms = next.min(start) - at;
                self.scenes.push(left);
            }
            if !inserted && next >= start {
                let covered = self.total_ms();
                if covered < start {
                    let mut gap = self.empty_slot(start - covered);
                    gap.duration_ms = start - covered;
                    self.scenes.push(gap);
                }
                self.scenes.push(scene.clone());
                inserted = true;
            }
            if next > end {
                let mut right = s;
                // A split scene needs a distinct identity.
                if at < end {
                    right.id = self.new_scene(right.template, Vec::new()).id;
                }
                right.duration_ms = next - at.max(end);
                self.scenes.push(right);
            }
            at = next;
        }
        if !inserted {
            if at < start {
                let mut gap = self.empty_slot(start - at);
                gap.duration_ms = start - at;
                self.scenes.push(gap);
            }
            self.scenes.push(scene);
        }
    }

    /// One photo per numbered lyric, strictly inside the SRT interval.
    /// All other times (including filled instrumental sections) stay fixed.
    pub fn place_lyric_photos(&mut self, first: usize, last: usize, photos: &[MediaId]) -> Result<usize, String> {
        if first > last || last >= self.lyrics.len() {
            return Err("SRT 시작·끝 번호를 확인해 주세요".into());
        }
        if photos.len() != last - first + 1 {
            return Err(format!("사진을 정확히 {}장 선택해 주세요", last - first + 1));
        }
        // Overlapping subtitles cannot each own a separate picture on one track.
        if self.lyrics.iter().any(|l| l.end_ms <= l.start_ms) || self.lyrics.windows(2).any(|w| w[0].end_ms > w[1].start_ms) {
            return Err("SRT 시간이 겹치거나 시작·끝 시간이 잘못되었습니다".into());
        }
        self.lyric_slots();
        for (i, &id) in (first..=last).zip(photos) {
            let l = &self.lyrics[i];
            let (start, end) = (l.start_ms, l.end_ms);
            let cell = self.new_cell(id);
            let mut scene = self.new_scene(Template::Single, vec![cell]);
            scene.duration_ms = end - start;
            scene.transition = Transition::default();
            self.replace_timed_slot(start, end, scene);
        }
        self.extend_lyric_timeline();
        Ok(photos.len())
    }

    /// A song imported after the photos still gets an independent outro slot.
    pub fn extend_lyric_timeline(&mut self) {
        if self.lyrics.is_empty() {
            return;
        }
        let end = self.audio_range().map_or(0, |(_, end)| end).max(self.lyrics.iter().map(|l| l.end_ms).max().unwrap_or(0));
        let total = self.total_ms();
        if total < end {
            let mut gap = self.empty_slot(end - total);
            gap.duration_ms = end - total;
            self.scenes.push(gap);
        }
    }

    /// Exact SRT boundaries, with separate empty slots for instrumental time.
    pub fn lyric_slots(&mut self) -> usize {
        if self.lyrics.is_empty() || self.scenes.iter().any(|s| !s.is_empty()) {
            return 0;
        }
        let end =
            self.total_ms().max(self.audio_range().map_or(0, |(_, e)| e)).max(self.lyrics.iter().map(|l| l.end_ms).max().unwrap_or(0));
        let mut bounds = vec![0, end];
        for l in &self.lyrics {
            bounds.extend([l.start_ms, l.end_ms]);
        }
        bounds.sort_unstable();
        bounds.dedup();
        self.scenes.clear();
        for w in bounds.windows(2) {
            let mut slot = self.empty_slot(w[1] - w[0]);
            slot.duration_ms = w[1] - w[0];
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
    fn numbered_photos_preserve_instrumentals_and_exact_sub_100ms_gaps() {
        let mut p = Project::new(100, 100);
        p.lyrics = vec![Lyric { start_ms: 2000, end_ms: 4000, text: "a".into() }, Lyric { start_ms: 4050, end_ms: 7000, text: "b".into() }];
        let ids = photos(&mut p, 5);
        p.insert_images(0, &ids[..1], Template::Single);
        p.scenes[0].duration_ms = 9000;
        let original = p.scenes[0].cells[0].media;
        p.place_lyric_photos(0, 1, &ids[1..3]).unwrap();
        assert_eq!(durations(&p), [2000, 2000, 50, 2950, 2000]);
        assert_eq!(p.total_ms(), 9000);
        assert_eq!(p.scenes[0].cells[0].media, original);
        assert_eq!(p.scenes[2].cells[0].media, original);
        assert_eq!(p.scenes[4].cells[0].media, original);
        assert_eq!(p.scenes[1].cells[0].media, Some(ids[1]));
        assert_eq!(p.scenes[3].cells[0].media, Some(ids[2]));
        let unique: std::collections::HashSet<_> = p.scenes.iter().map(|s| s.id).collect();
        assert_eq!(unique.len(), p.scenes.len());
        // Replacing a subset does not consume or shift an earlier lyric's photo.
        p.place_lyric_photos(1, 1, &ids[3..4]).unwrap();
        assert_eq!(p.scenes[1].cells[0].media, Some(ids[1]));
        assert_eq!(p.scenes[3].cells[0].media, Some(ids[3]));
        assert_eq!(durations(&p), [2000, 2000, 50, 2950, 2000]);
        let before = p.clone();
        assert!(p.place_lyric_photos(0, 1, &ids[..1]).is_err());
        assert_eq!(p, before);
        assert!(p.place_lyric_photos(1, 0, &[]).is_err());
        p.lyrics[1].start_ms = 3999;
        assert!(p.place_lyric_photos(0, 1, &ids[..2]).is_err());
    }

    #[test]
    fn empty_project_keeps_intro_and_gap_fill_does_not_shift_lyrics() {
        let mut p = Project::new(100, 100);
        p.lyrics = vec![Lyric { start_ms: 2000, end_ms: 5000, text: "a".into() }];
        let ids = photos(&mut p, 4);
        p.place_lyric_photos(0, 0, &ids[..1]).unwrap();
        assert_eq!(durations(&p), [2000, 3000]);
        assert!(p.scenes[0].is_empty());
        assert_eq!(p.fill_gap(0, &ids[1..]), 0..3);
        assert_eq!(p.scene_start_ms(3), 2000);
        assert_eq!(p.scenes[3].cells[0].media, Some(ids[0]));
        assert_eq!(p.total_ms(), 5000);
    }

    #[test]
    fn later_audio_adds_outro_and_partial_number_range_keeps_other_lyric_slots() {
        let mut p = Project::new(100, 100);
        p.lyrics = vec![Lyric { start_ms: 1000, end_ms: 2000, text: "a".into() }, Lyric { start_ms: 3000, end_ms: 4000, text: "b".into() }];
        let ids = photos(&mut p, 1);
        p.place_lyric_photos(1, 1, &ids).unwrap();
        assert_eq!(durations(&p), [1000, 1000, 1000, 1000]);
        assert!(p.scenes[1].is_empty());
        assert_eq!(p.scenes[3].cells[0].media, Some(ids[0]));
        let audio = p.add_media("song", "/song.wav", MediaKind::Audio, Some(6000));
        p.set_audio(audio);
        p.extend_lyric_timeline();
        assert_eq!(durations(&p), [1000, 1000, 1000, 1000, 2000]);
        assert!(p.scenes[4].is_empty());
        assert_eq!(p.scene_start_ms(3), 3000);
        p.clear_scenes(&[3]);
        p.scenes.last_mut().unwrap().duration_ms = 5000;
        let total = p.total_ms();
        p.place_lyric_photos(0, 0, &ids).unwrap();
        assert_eq!(p.total_ms(), total, "existing empty tail also survives");
    }

    #[test]
    fn lyric_slots_then_photos_drop_in() {
        let mut p = Project::new(100, 100);
        p.lyrics = vec![
            Lyric { start_ms: 2000, end_ms: 4000, text: "a".into() },
            Lyric { start_ms: 5000, end_ms: 7000, text: "b".into() },
            Lyric { start_ms: 8000, end_ms: 9500, text: "c".into() },
        ];
        assert_eq!(p.lyric_slots(), 6);
        assert_eq!(durations(&p), [2000, 2000, 1000, 2000, 1000, 1500], "SRT boundaries and instrumental gaps");
        let ids = photos(&mut p, 2);
        assert_eq!(p.fill_empty(&ids), 2);
        assert!(!p.scenes[0].is_empty() && !p.scenes[1].is_empty() && p.scenes[2].is_empty(), "remaining slots are empty");
        let more = photos(&mut p, 3);
        assert_eq!(p.fill_gap(2, &more[1..]), 2..4);
        assert_eq!(durations(&p), [2000, 2000, 500, 500, 2000, 1000, 1500], "the gap's time shared");
        assert_eq!(p.lyric_slots(), 0, "never over photos");
    }
}

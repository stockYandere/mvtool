//! Editing operations. Each one leaves the project valid; callers record undo
//! history around them (see [`crate::History`]).

use std::ops::Range;

use crate::model::*;
use crate::template::Template;

/// Outcome of [`Project::sync_to_lyrics`], for telling the user what happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncReport {
    pub synced: usize,
    /// Lyrics that had no scene left to show with them.
    pub lyrics_left: usize,
    /// Scenes after the last lyric, which kept their durations.
    pub scenes_left: usize,
}

impl Project {
    /// Adds a media file, or returns the existing entry for the same path.
    pub fn add_media(&mut self, name: &str, path: &str, kind: MediaKind, duration_ms: Option<u64>) -> MediaId {
        if let Some(m) = self.media.iter_mut().find(|m| m.path == path && m.kind == kind) {
            if duration_ms.is_some() {
                m.duration_ms = duration_ms;
            }
            return m.id;
        }
        let id = self.alloc_id();
        self.media.push(Media { id, name: name.to_string(), path: path.to_string(), kind, duration_ms });
        id
    }

    /// Removes a media file and every use of it.
    pub fn remove_media(&mut self, id: MediaId) {
        self.media.retain(|m| m.id != id);
        for cell in self.scenes.iter_mut().flat_map(|s| s.cells.iter_mut()) {
            if cell.media == Some(id) {
                cell.media = None;
            }
        }
        if self.audio.as_ref().is_some_and(|a| a.media == id) {
            self.audio = None;
        }
        self.overlays.retain(|o| o.text.is_some() || o.media != id);
    }

    /// Places a picture over the scenes from `start_ms` for `duration_ms`.
    pub fn add_overlay(&mut self, media: MediaId, start_ms: u64, duration_ms: u64) -> u32 {
        let id = self.alloc_id();
        // Stagger new overlays so several dropped at once don't hide each other.
        let n = self.overlays.iter().filter(|o| o.start_ms < start_ms + duration_ms && start_ms < o.end_ms).count();
        let x = [0.5, 0.25, 0.75, 0.35, 0.65][n % 5];
        self.overlays.push(Overlay { id, media, start_ms, end_ms: start_ms + duration_ms.max(MIN_SCENE_MS), x, ..Overlay::default() });
        id
    }

    /// Adds a text title over the scenes from `start_ms`.
    pub fn add_text_overlay(&mut self, text: &str, start_ms: u64, duration_ms: u64) -> u32 {
        let id = self.alloc_id();
        self.overlays.push(Overlay {
            id,
            start_ms,
            end_ms: start_ms + duration_ms.max(MIN_SCENE_MS),
            y: 0.55,
            size: 0.1,
            bounce: false,
            fade_ms: 300,
            text: Some(text.to_string()),
            ..Overlay::default()
        });
        id
    }

    pub fn overlay_index(&self, id: u32) -> Option<usize> {
        self.overlays.iter().position(|o| o.id == id)
    }

    /// Adds a lyric line at `start_ms`, keeping the list in time order. Returns its index.
    pub fn insert_lyric(&mut self, start_ms: u64, duration_ms: u64, text: &str) -> usize {
        let lyric = Lyric { start_ms, end_ms: start_ms + duration_ms.max(MIN_SCENE_MS), text: text.to_string() };
        let at = self.lyrics.partition_point(|l| l.start_ms <= start_ms);
        self.lyrics.insert(at, lyric);
        at
    }

    /// Re-sorts lyrics after their times were edited. Returns the new index of `index`.
    pub fn sort_lyrics(&mut self, index: usize) -> usize {
        let Some(moved) = self.lyrics.get(index).cloned() else { return index };
        self.lyrics.sort_by_key(|l| (l.start_ms, l.end_ms));
        self.lyrics.iter().position(|l| *l == moved).unwrap_or(index)
    }

    pub fn set_audio(&mut self, media: MediaId) {
        self.audio = Some(AudioTrack { media, ..AudioTrack::default() });
    }

    pub fn new_scene(&mut self, template: Template, cells: Vec<Cell>) -> Scene {
        Scene {
            id: self.alloc_id(),
            duration_ms: self.settings.default_scene_ms.max(MIN_SCENE_MS),
            template,
            ratio: template.default_ratio(),
            cells,
            transition: self.settings.default_transition,
            look: None,
        }
    }

    /// Inserts pictures at `at`, filling `template` cells in order, one scene per group.
    /// Returns the range of new scene indices.
    pub fn insert_images(&mut self, at: usize, images: &[MediaId], template: Template) -> Range<usize> {
        let at = at.min(self.scenes.len());
        let per = template.cell_count();
        let new: Vec<Scene> = images
            .chunks(per)
            .map(|group| {
                let cells = group.iter().map(|&m| self.new_cell(m)).collect();
                self.new_scene(template, cells)
            })
            .collect();
        let n = new.len();
        self.scenes.splice(at..at, new);
        at..at + n
    }

    /// A cell showing `media` with the default framing and the project's default motion.
    pub fn new_cell(&self, media: MediaId) -> Cell {
        Cell { media: Some(media), motion: self.settings.default_motion, ..Cell::default() }
    }

    /// Re-packs the pictures of scenes `start..=end` into scenes of `template`,
    /// keeping their order and the range's total length, so everything after it
    /// keeps its timing. Returns the new scenes' range.
    pub fn regroup_range(&mut self, start: usize, end: usize, template: Template) -> Range<usize> {
        let end = end.min(self.scenes.len().saturating_sub(1));
        if start > end || self.scenes.is_empty() {
            return start..start;
        }
        let old: Vec<Scene> = self.scenes.drain(start..=end).collect();
        let total: u64 = old.iter().map(|s| s.duration_ms).sum();
        let images: Vec<MediaId> = old.iter().flat_map(|s| s.cells.iter().filter_map(|c| c.media)).collect();
        let range = self.insert_images(start, &images, template);
        let n = range.len() as u64;
        if n > 0 {
            let total = total.max(n * MIN_SCENE_MS);
            let mut prev = 0;
            for (k, s) in self.scenes[range.clone()].iter_mut().enumerate() {
                let next = total * (k as u64 + 1) / n;
                s.duration_ms = next - prev;
                prev = next;
            }
            // The first new scene comes in the way the old first one did.
            self.scenes[range.start].transition = old[0].transition;
        }
        range
    }

    /// Re-packs every picture on the track into scenes of `template`, keeping order,
    /// and spreads the old total length over the new scenes.
    pub fn regroup(&mut self, template: Template) {
        let total = self.total_ms();
        let images: Vec<MediaId> = self.scenes.iter().flat_map(|s| s.cells.iter().filter_map(|c| c.media)).collect();
        self.scenes.clear();
        self.insert_images(0, &images, template);
        if total > 0 {
            self.spread_evenly(total);
        }
    }

    /// Divides `total` between all scenes as evenly as whole milliseconds allow.
    pub fn spread_evenly(&mut self, total: u64) {
        let n = self.scenes.len() as u64;
        if n == 0 {
            return;
        }
        let total = total.max(n * MIN_SCENE_MS);
        let mut prev = 0;
        for (i, s) in self.scenes.iter_mut().enumerate() {
            let next = total * (i as u64 + 1) / n;
            s.duration_ms = next - prev;
            prev = next;
        }
    }

    /// Makes the video exactly as long as the music.
    pub fn fit_to_audio(&mut self) -> bool {
        match self.audio_range() {
            Some((_, end)) if !self.scenes.is_empty() => {
                self.spread_evenly(end);
                true
            }
            _ => false,
        }
    }

    /// Times scenes to lyrics: scene `k` changes when lyric `first_lyric + k` starts,
    /// and each picture stays until the next lyric starts (no black gaps). The first
    /// scene also covers the intro before its lyric.
    pub fn sync_to_lyrics(&mut self, first_lyric: usize) -> SyncReport {
        let lyrics: Vec<&Lyric> = self.lyrics.iter().skip(first_lyric).collect();
        let n = self.scenes.len();
        let k = n.min(lyrics.len());
        if k == 0 {
            return SyncReport { synced: 0, lyrics_left: lyrics.len(), scenes_left: n };
        }
        let mut bounds = vec![0u64];
        for lyric in &lyrics[1..k] {
            bounds.push(lyric.start_ms);
        }
        let end = if k < n {
            lyrics[k - 1].end_ms
        } else {
            // Out of scenes: the last picture stays until the music (or lyrics) end.
            let lyric_end = lyrics.iter().map(|l| l.end_ms).max().unwrap_or(0);
            self.audio_range().map_or(lyric_end, |(_, e)| e.max(lyrics[k - 1].end_ms))
        };
        bounds.push(end);
        for i in 1..bounds.len() {
            bounds[i] = bounds[i].max(bounds[i - 1] + MIN_SCENE_MS);
        }
        for (i, s) in self.scenes.iter_mut().take(k).enumerate() {
            s.duration_ms = bounds[i + 1] - bounds[i];
        }
        SyncReport { synced: k, lyrics_left: lyrics.len() - k, scenes_left: n - k }
    }

    /// Cuts on the beat: every scene lasts `beats_per_scene` beats, the first one
    /// also covers the time before the first beat.
    pub fn sync_to_beats(&mut self, beats_per_scene: u32) -> bool {
        let Some(beat) = self.beat else { return false };
        if beat.bpm.is_nan() || beat.bpm <= 0.0 || beats_per_scene == 0 || self.scenes.is_empty() {
            return false;
        }
        let step = 60_000.0 * beats_per_scene as f64 / beat.bpm as f64;
        let mut prev = 0u64;
        for (i, s) in self.scenes.iter_mut().enumerate() {
            let next = (beat.offset_ms as f64 + step * (i + 1) as f64).round() as u64;
            s.duration_ms = next.saturating_sub(prev).max(MIN_SCENE_MS);
            prev += s.duration_ms;
        }
        true
    }

    pub fn remove_scenes(&mut self, indices: &[usize]) {
        let mut i = 0;
        self.scenes.retain(|_| {
            let keep = !indices.contains(&i);
            i += 1;
            keep
        });
    }

    /// Moves a scene so it ends up at index `to` (in the list after removal).
    pub fn move_scene(&mut self, from: usize, to: usize) {
        if from >= self.scenes.len() {
            return;
        }
        let s = self.scenes.remove(from);
        let to = to.min(self.scenes.len());
        self.scenes.insert(to, s);
    }

    pub fn duplicate_scene(&mut self, index: usize) -> Option<usize> {
        let mut copy = self.scenes.get(index)?.clone();
        copy.id = self.alloc_id();
        self.scenes.insert(index + 1, copy);
        Some(index + 1)
    }

    /// Inserts copies of `scenes` at `at` with fresh ids. Returns the new index range.
    pub fn paste_scenes(&mut self, at: usize, scenes: &[Scene]) -> Range<usize> {
        let at = at.min(self.scenes.len());
        let copies: Vec<Scene> = scenes
            .iter()
            .map(|s| {
                let mut c = s.clone();
                c.id = self.alloc_id();
                c
            })
            .collect();
        let n = copies.len();
        self.scenes.splice(at..at, copies);
        at..at + n
    }

    /// Cuts away the part of the scene under `t` before `t` (CapCut's Q).
    pub fn trim_start_to(&mut self, t: u64) -> bool {
        let Some((i, local)) = self.scene_at(t) else { return false };
        if local == 0 || self.scenes[i].duration_ms - local < MIN_SCENE_MS {
            return false;
        }
        self.scenes[i].duration_ms -= local;
        true
    }

    /// Cuts away the part of the scene under `t` after `t` (CapCut's W).
    pub fn trim_end_to(&mut self, t: u64) -> bool {
        let Some((i, local)) = self.scene_at(t) else { return false };
        if local < MIN_SCENE_MS || t >= self.total_ms() {
            return false;
        }
        self.scenes[i].duration_ms = local;
        true
    }

    /// Splits the scene under `t` into two scenes showing the same frame.
    pub fn split_at(&mut self, t: u64) -> Option<usize> {
        let (i, local) = self.scene_at(t)?;
        if local < MIN_SCENE_MS || self.scenes[i].duration_ms - local < MIN_SCENE_MS {
            return None;
        }
        let mut second = self.scenes[i].clone();
        second.id = self.alloc_id();
        second.duration_ms = self.scenes[i].duration_ms - local;
        second.transition = Transition::default();
        self.scenes[i].duration_ms = local;
        self.scenes.insert(i + 1, second);
        Some(i + 1)
    }

    pub fn set_scene_duration(&mut self, index: usize, ms: u64) {
        if let Some(s) = self.scenes.get_mut(index) {
            s.duration_ms = ms.max(MIN_SCENE_MS);
        }
    }

    /// Changes a scene's template, keeping its pictures in order. Pictures that no
    /// longer fit move into new scenes right after it, so nothing is lost.
    pub fn set_template(&mut self, index: usize, template: Template) {
        let Some(scene) = self.scenes.get_mut(index) else { return };
        if scene.template != template {
            scene.ratio = template.default_ratio();
        }
        scene.template = template;
        let per = template.cell_count();
        let filled: Vec<Cell> = scene.cells.drain(..).filter(|c| c.media.is_some()).collect();
        let mut groups = filled.chunks(per).map(<[Cell]>::to_vec);
        scene.cells = groups.next().unwrap_or_default();
        let (duration, transition) = (scene.duration_ms, scene.transition);
        let extra: Vec<Vec<Cell>> = groups.collect();
        for (offset, cells) in extra.into_iter().enumerate() {
            let mut s = self.new_scene(template, cells);
            s.duration_ms = duration;
            s.transition = transition;
            self.scenes.insert(index + 1 + offset, s);
        }
    }

    /// Fills the empty cells of a scene with pictures taken from the scenes after
    /// it, in order. A following scene that gives up all its pictures is removed
    /// and its time is added to this scene, so everything later keeps its timing.
    /// Returns how many pictures moved.
    pub fn fill_from_next(&mut self, index: usize) -> usize {
        let Some(scene) = self.scenes.get_mut(index) else { return 0 };
        let per = scene.template.cell_count();
        scene.cells.truncate(per);
        scene.cells.resize_with(per, Cell::default);
        let mut moved = 0;
        while let Some(slot) = self.scenes[index].cells.iter().position(|c| c.media.is_none()) {
            let Some(next) = self.scenes.get_mut(index + 1) else { break };
            if let Some(k) = next.cells.iter().position(|c| c.media.is_some()) {
                let mut cell = next.cells.remove(k);
                cell.pan_x = 0.0;
                cell.pan_y = 0.0;
                cell.zoom = 1.0;
                self.scenes[index].cells[slot] = cell;
                moved += 1;
            }
            if self.scenes[index + 1].cells.iter().all(|c| c.media.is_none()) {
                let gone = self.scenes.remove(index + 1);
                self.scenes[index].duration_ms += gone.duration_ms;
            }
        }
        moved
    }

    /// Puts a picture into a specific cell (used when dropping onto the preview).
    pub fn set_cell_media(&mut self, index: usize, cell: usize, media: MediaId) {
        let Some(scene) = self.scenes.get_mut(index) else { return };
        if cell >= scene.template.cell_count() {
            return;
        }
        if scene.cells.len() <= cell {
            scene.cells.resize_with(cell + 1, Cell::default);
        }
        // A replaced picture keeps the cell's framing; an empty cell starts fresh.
        let motion = self.settings.default_motion;
        scene.cells[cell] = match scene.cells[cell].media {
            Some(_) => Cell { media: Some(media), ..scene.cells[cell].clone() },
            None => Cell { media: Some(media), motion, ..Cell::default() },
        };
    }
}

/// Builds timed lyrics from tapped start times: each line lasts until the next
/// tap, the last one for `last_ms`. Lines without a tap are left out.
pub fn lyrics_from_taps(lines: &[String], taps: &[u64], last_ms: u64) -> Vec<Lyric> {
    let n = lines.len().min(taps.len());
    (0..n)
        .map(|i| {
            let start_ms = taps[i];
            let end_ms = if i + 1 < n { taps[i + 1] } else { start_ms + last_ms };
            Lyric { start_ms, end_ms: end_ms.max(start_ms + MIN_SCENE_MS), text: lines[i].clone() }
        })
        .collect()
}

/// Splits pasted lyrics into lines, dropping blank lines.
pub fn lyric_lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

impl Project {
    pub fn set_all_transitions(&mut self, transition: Transition) {
        self.settings.default_transition = transition;
        for s in &mut self.scenes {
            s.transition = transition;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Lyric;

    fn project_with_images(n: u32) -> (Project, Vec<MediaId>) {
        let mut p = Project::default();
        let ids: Vec<_> = (0..n).map(|i| p.add_media(&format!("{i}.png"), &format!("/x/{i}.png"), MediaKind::Image, None)).collect();
        (p, ids)
    }

    fn lyric(s: u64, e: u64) -> Lyric {
        Lyric { start_ms: s, end_ms: e, text: String::new() }
    }

    #[test]
    fn dropping_many_images_makes_a_sequence() {
        let (mut p, ids) = project_with_images(4);
        assert_eq!(p.insert_images(0, &ids, Template::Single), 0..4);
        assert_eq!(p.total_ms(), 12_000);
        assert_eq!(p.scenes[2].cells[0].media, Some(ids[2]));
    }

    #[test]
    fn templates_group_images() {
        let (mut p, ids) = project_with_images(5);
        p.insert_images(0, &ids, Template::Columns2);
        assert_eq!(p.scenes.len(), 3);
        assert_eq!(p.scenes[2].cells.len(), 1);
        p.regroup(Template::Grid4);
        assert_eq!(p.scenes.len(), 2);
        assert_eq!(p.total_ms(), 9_000);
    }

    #[test]
    fn media_is_deduplicated_by_path() {
        let mut p = Project::default();
        let a = p.add_media("a", "/a.png", MediaKind::Image, None);
        assert_eq!(p.add_media("a", "/a.png", MediaKind::Image, None), a);
    }

    #[test]
    fn lyrics_sync_fills_gaps() {
        let (mut p, ids) = project_with_images(3);
        p.insert_images(0, &ids, Template::Single);
        p.lyrics = vec![lyric(1000, 4000), lyric(5000, 7000), lyric(9000, 10_000)];
        let r = p.sync_to_lyrics(0);
        assert_eq!(r, SyncReport { synced: 3, lyrics_left: 0, scenes_left: 0 });
        let d: Vec<u64> = p.scenes.iter().map(|s| s.duration_ms).collect();
        assert_eq!(d, vec![5000, 4000, 1000]);
    }

    #[test]
    fn lyrics_sync_with_more_scenes_keeps_the_rest() {
        let (mut p, ids) = project_with_images(3);
        p.insert_images(0, &ids, Template::Single);
        p.lyrics = vec![lyric(1000, 4000), lyric(5000, 7000)];
        let r = p.sync_to_lyrics(0);
        assert_eq!(r.scenes_left, 1);
        let d: Vec<u64> = p.scenes.iter().map(|s| s.duration_ms).collect();
        assert_eq!(d, vec![5000, 2000, 3000]);
    }

    #[test]
    fn lyrics_sync_extends_last_scene_to_music_end() {
        let (mut p, ids) = project_with_images(2);
        p.insert_images(0, &ids, Template::Single);
        let song = p.add_media("song", "/s.mp3", MediaKind::Audio, Some(20_000));
        p.set_audio(song);
        p.lyrics = vec![lyric(1000, 4000), lyric(5000, 7000), lyric(8000, 9000)];
        let r = p.sync_to_lyrics(0);
        assert_eq!(r.lyrics_left, 1);
        assert_eq!(p.total_ms(), 20_000);
    }

    #[test]
    fn fit_and_beats() {
        let (mut p, ids) = project_with_images(3);
        p.insert_images(0, &ids, Template::Single);
        let song = p.add_media("song", "/s.mp3", MediaKind::Audio, Some(10_000));
        p.set_audio(song);
        assert!(p.fit_to_audio());
        assert_eq!(p.total_ms(), 10_000);

        p.beat = Some(Beat { bpm: 120.0, offset_ms: 250 });
        assert!(p.sync_to_beats(4));
        let d: Vec<u64> = p.scenes.iter().map(|s| s.duration_ms).collect();
        assert_eq!(d, vec![2250, 2000, 2000]);
    }

    #[test]
    fn split_move_duplicate_remove() {
        let (mut p, ids) = project_with_images(2);
        p.insert_images(0, &ids, Template::Single);
        assert_eq!(p.split_at(1000), Some(1));
        assert_eq!(p.scenes.len(), 3);
        assert_eq!(p.total_ms(), 6000);
        p.move_scene(0, 2);
        assert_eq!(p.scenes[2].cells[0].media, Some(ids[0]));
        p.duplicate_scene(0);
        p.remove_scenes(&[0, 1]);
        assert_eq!(p.scenes.len(), 2);
    }

    #[test]
    fn changing_template_never_loses_pictures() {
        let (mut p, ids) = project_with_images(4);
        p.insert_images(0, &ids, Template::Grid4);
        p.set_template(0, Template::Columns2);
        assert_eq!(p.scenes.len(), 2);
        let all: Vec<_> = p.scenes.iter().flat_map(|s| s.cells.iter().filter_map(|c| c.media)).collect();
        assert_eq!(all, ids);
    }

    #[test]
    fn filling_cells_pulls_later_pictures_and_keeps_timing() {
        let (mut p, ids) = project_with_images(5);
        p.insert_images(0, &ids, Template::Single);
        p.set_template(1, Template::Columns3);
        let after = p.scene_start_ms(4);
        assert_eq!(p.fill_from_next(1), 2);
        assert_eq!(p.scenes.len(), 3);
        let s = &p.scenes[1];
        assert_eq!(s.cells.iter().map(|c| c.media).collect::<Vec<_>>(), vec![Some(ids[1]), Some(ids[2]), Some(ids[3])]);
        assert_eq!(s.duration_ms, 9000);
        // The picture after the pulled ones still starts at the same time.
        assert_eq!(p.scene_start_ms(2), after);
        // At the end of the track there is nothing to pull.
        p.set_template(2, Template::Grid4);
        assert_eq!(p.fill_from_next(2), 0);
    }

    #[test]
    fn overlays_and_lyric_edits() {
        let (mut p, ids) = project_with_images(2);
        let a = p.add_overlay(ids[0], 1000, 3000);
        let b = p.add_overlay(ids[1], 2000, 3000);
        assert_eq!(p.overlays[p.overlay_index(a).unwrap()].end_ms, 4000);
        assert_ne!(p.overlays[0].x, p.overlays[1].x, "overlapping overlays are staggered");
        p.remove_media(ids[1]);
        assert!(p.overlay_index(b).is_none());

        p.lyrics = vec![lyric(1000, 2000), lyric(5000, 6000)];
        assert_eq!(p.insert_lyric(3000, 1000, "new"), 1);
        p.lyrics[1].start_ms = 7000;
        p.lyrics[1].end_ms = 8000;
        assert_eq!(p.sort_lyrics(1), 2);
    }

    #[test]
    fn tapping_lyrics() {
        let lines = lyric_lines("첫 줄\n\n  둘째 줄 \n셋째");
        assert_eq!(lines, ["첫 줄", "둘째 줄", "셋째"]);
        let l = lyrics_from_taps(&lines, &[500, 2500], 3000);
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].start_ms, l[0].end_ms, l[1].end_ms), (500, 2500, 5500));
    }

    #[test]
    fn paste_and_trim_like_capcut() {
        let (mut p, ids) = project_with_images(2);
        p.insert_images(0, &ids, Template::Single);
        let copied = vec![p.scenes[0].clone()];
        let r = p.paste_scenes(1, &copied);
        assert_eq!(r, 1..2);
        assert_ne!(p.scenes[1].id, p.scenes[0].id);
        assert_eq!(p.scenes[1].cells, p.scenes[0].cells);
        // Q at 1 s into the second scene: it now starts there and is 2 s long.
        assert!(p.trim_start_to(4000));
        assert_eq!(p.scenes[1].duration_ms, 2000);
        assert_eq!(p.total_ms(), 8000);
        // W at 0.5 s into the first scene.
        assert!(p.trim_end_to(500));
        assert_eq!(p.scenes[0].duration_ms, 500);
        assert!(!p.trim_start_to(500), "trimming at a scene boundary does nothing");
    }

    #[test]
    fn removing_media_clears_its_uses() {
        let (mut p, ids) = project_with_images(2);
        p.insert_images(0, &ids, Template::Single);
        p.remove_media(ids[0]);
        assert_eq!(p.scenes[0].cells[0].media, None);
    }
}

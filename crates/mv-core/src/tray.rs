//! The photo tray: pictures that belong to the project but sit in no cell, kept
//! in arrival order. Only project data; rendering never looks at it.

use std::collections::HashSet;

use crate::model::{Cell, MediaId, MediaKind, Project};

impl Project {
    fn cell_media(&self) -> HashSet<MediaId> {
        self.scenes.iter().flat_map(|s| s.cells.iter().filter_map(|c| c.media)).collect()
    }

    fn sticker_media(&self) -> HashSet<MediaId> {
        self.overlays.iter().filter(|o| o.text.is_none()).map(|o| o.media).collect()
    }

    /// Can sit in the tray: an existing photo that is neither in a cell nor a sticker.
    fn trayable(&self, id: MediaId, cells: &HashSet<MediaId>, stickers: &HashSet<MediaId>) -> bool {
        !cells.contains(&id) && !stickers.contains(&id) && self.media(id).is_some_and(|m| m.kind == MediaKind::Image)
    }

    /// Starts the tray of a project that has none: every unused photo, in the
    /// order they were added to the project.
    pub fn init_photo_tray(&mut self) {
        if self.photo_tray.is_some() {
            return;
        }
        let (cells, stickers) = (self.cell_media(), self.sticker_media());
        let tray = self.media.iter().map(|m| m.id).filter(|&id| self.trayable(id, &cells, &stickers)).collect();
        self.photo_tray = Some(tray);
    }

    /// Keeps the tray in step after an edit: photos now in a cell leave it, photos
    /// that left the cells during the edit (replaced, scene deleted) join at the end.
    pub fn sync_photo_tray(&mut self, before: &Project) {
        self.init_photo_tray();
        let (cells, stickers) = (self.cell_media(), self.sticker_media());
        let mut tray = self.photo_tray.take().unwrap_or_default();
        tray.retain(|&id| self.trayable(id, &cells, &stickers));
        for s in &before.scenes {
            for id in s.cells.iter().filter_map(|c| c.media) {
                if !tray.contains(&id) && self.trayable(id, &cells, &stickers) {
                    tray.push(id);
                }
            }
        }
        self.photo_tray = Some(tray);
    }

    /// Adds photos to the end of the tray (those not already used or waiting).
    pub fn add_to_photo_tray(&mut self, ids: &[MediaId]) {
        self.init_photo_tray();
        let (cells, stickers) = (self.cell_media(), self.sticker_media());
        let mut tray = self.photo_tray.take().unwrap_or_default();
        for &id in ids {
            if !tray.contains(&id) && self.trayable(id, &cells, &stickers) {
                tray.push(id);
            }
        }
        self.photo_tray = Some(tray);
    }

    /// Puts a photo into a cell with the default framing (fill, no zoom, centred,
    /// the project's default motion), replacing whatever was there.
    pub fn place_photo(&mut self, index: usize, cell: usize, media: MediaId) -> bool {
        let fresh = self.new_cell(media);
        let Some(scene) = self.scenes.get_mut(index) else { return false };
        if cell >= scene.template.cell_count() {
            return false;
        }
        if scene.cells.len() <= cell {
            scene.cells.resize_with(cell + 1, Cell::default);
        }
        scene.cells[cell] = fresh;
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::{MediaKind, Project, Template};

    fn photos(p: &mut Project, names: &[&str]) -> Vec<u32> {
        names.iter().map(|n| p.add_media(n, &format!("/{n}"), MediaKind::Image, None)).collect()
    }

    fn edit(p: &mut Project, f: impl FnOnce(&mut Project)) {
        let before = p.clone();
        f(p);
        p.sync_photo_tray(&before);
    }

    #[test]
    fn old_projects_start_with_their_unused_photos() {
        let mut p = Project::new(100, 100);
        let ids = photos(&mut p, &["a", "b", "c", "sticker"]);
        p.insert_images(0, &[ids[1]], Template::Single);
        p.add_overlay(ids[3], 0, 1000);
        p.init_photo_tray();
        assert_eq!(p.photo_tray, Some(vec![ids[0], ids[2]]), "unused photos, not the sticker");
    }

    #[test]
    fn placing_replacing_and_deleting_move_photos_in_and_out() {
        let mut p = Project::new(100, 100);
        p.photo_tray = Some(vec![]);
        let ids = photos(&mut p, &["a", "b", "c", "d"]);
        edit(&mut p, |p| {
            p.insert_images(0, &ids[..2], Template::Single);
        });
        edit(&mut p, |p| p.add_to_photo_tray(&ids[2..]));
        assert_eq!(p.photo_tray, Some(vec![ids[2], ids[3]]));

        // Placed: leaves the tray; the replaced photo comes back at the end.
        edit(&mut p, |p| {
            assert!(p.place_photo(0, 0, ids[2]));
        });
        assert_eq!(p.photo_tray, Some(vec![ids[3], ids[0]]));
        assert_eq!(p.scenes[0].cells[0].zoom, 1.0);

        // A deleted scene's photo returns, unless another scene still uses it.
        edit(&mut p, |p| {
            p.split_at(1000);
        });
        edit(&mut p, |p| p.remove_scenes(&[0]));
        assert_eq!(p.photo_tray, Some(vec![ids[3], ids[0]]), "c is still in the other half");
        edit(&mut p, |p| p.remove_scenes(&[1]));
        assert_eq!(p.photo_tray, Some(vec![ids[3], ids[0], ids[1]]));

        // Already used or waiting photos aren't added twice; cells beyond the layout are refused.
        edit(&mut p, |p| p.add_to_photo_tray(&[ids[2], ids[3]]));
        assert_eq!(p.photo_tray, Some(vec![ids[3], ids[0], ids[1]]));
        assert!(!p.place_photo(0, 1, ids[3]));
    }

    #[test]
    fn regroup_range_keeps_the_rest_and_the_timing() {
        let mut p = Project::new(100, 100);
        p.settings.default_motion = crate::Motion::None;
        let ids = photos(&mut p, &["a", "b", "c", "d", "e"]);
        p.insert_images(0, &ids, Template::Single);
        assert!(p.scenes.iter().all(|s| s.cells[0].motion == crate::Motion::None), "new photos use the default motion");
        for (i, ms) in [1000, 1000, 1000, 1500, 2000].into_iter().enumerate() {
            p.set_scene_duration(i, ms);
        }
        let r = p.regroup_range(1, 3, Template::Rows3);
        assert_eq!(r, 1..2);
        assert_eq!(p.scenes.len(), 3);
        assert_eq!(p.scenes[1].cells.iter().map(|c| c.media.unwrap()).collect::<Vec<_>>(), &ids[1..4]);
        assert_eq!(p.scenes[1].duration_ms, 3500, "the range keeps its length");
        assert_eq!(p.scenes[0].template, Template::Single);
        assert_eq!(p.scenes[2].template, Template::Single);
        assert_eq!(p.scene_start_ms(2), 4500, "later scenes keep their timing");
    }
}

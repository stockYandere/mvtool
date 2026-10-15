//! Snapshot undo/redo. Projects are small (paths and numbers), so whole copies are cheap.

use crate::model::Project;

#[derive(Default)]
pub struct History {
    undo: Vec<Project>,
    redo: Vec<Project>,
}

const LIMIT: usize = 300;

impl History {
    /// Records the state *before* an edit.
    pub fn push(&mut self, before: Project) {
        if self.undo.last() == Some(&before) {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, current: &mut Project) -> bool {
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(current, prev));
        true
    }

    pub fn redo(&mut self, current: &mut Project) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(current, next));
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo() {
        let mut h = History::default();
        let mut p = Project::default();
        h.push(p.clone());
        p.settings.fps = 60;
        assert!(h.undo(&mut p));
        assert_eq!(p.settings.fps, 30);
        assert!(h.redo(&mut p));
        assert_eq!(p.settings.fps, 60);
        assert!(!h.redo(&mut p));
    }
}

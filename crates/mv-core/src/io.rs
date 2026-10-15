//! Saving and loading `.mvproj` files. Media stays in place on disk; the project
//! stores paths, relative to the project file when the media sits beside it.

use std::path::{Path, PathBuf};

use crate::Error;
use crate::model::{PROJECT_VERSION, Project};

pub const EXTENSION: &str = "mvproj";

pub fn to_json(project: &Project) -> String {
    serde_json::to_string_pretty(project).expect("project serializes")
}

pub fn from_json(text: &str) -> Result<Project, Error> {
    let p: Project = serde_json::from_str(text).map_err(|e| Error::Project(e.to_string()))?;
    if p.version > PROJECT_VERSION {
        return Err(Error::Project(format!("더 새로운 버전({})에서 만든 프로젝트입니다.", p.version)));
    }
    Ok(p)
}

/// Writes the project next to a temporary file first so a crash never leaves a half-written file.
pub fn save(project: &Project, path: &Path) -> Result<(), Error> {
    let base = path.parent().unwrap_or(Path::new("."));
    let mut copy = project.clone();
    for m in &mut copy.media {
        m.path = relative_to(Path::new(&m.path), base);
    }
    let tmp = path.with_extension("mvproj.tmp");
    std::fs::write(&tmp, to_json(&copy))?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load(path: &Path) -> Result<Project, Error> {
    let mut p = from_json(&std::fs::read_to_string(path)?)?;
    let base = path.parent().unwrap_or(Path::new("."));
    for m in &mut p.media {
        let media_path = Path::new(&m.path);
        if media_path.is_relative() {
            m.path = base.join(media_path).to_string_lossy().into_owned();
        }
    }
    Ok(p)
}

fn relative_to(path: &Path, base: &Path) -> String {
    match path.strip_prefix(base) {
        Ok(rel) if base.is_absolute() => rel.to_string_lossy().replace('\\', "/"),
        _ => path.to_string_lossy().into_owned(),
    }
}

/// Lists media whose files are missing, so the UI can ask the user to relink them.
pub fn missing_media(project: &Project) -> Vec<PathBuf> {
    project.media.iter().map(|m| PathBuf::from(&m.path)).filter(|p| !p.exists()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MediaKind;
    use crate::template::Template;

    #[test]
    fn save_and_load_keep_paths_working() {
        let dir = std::env::temp_dir().join(format!("mvcore-io-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pics")).unwrap();
        let pic = dir.join("pics/a.png");
        std::fs::write(&pic, b"x").unwrap();

        let mut p = Project::default();
        let id = p.add_media("a.png", &pic.to_string_lossy(), MediaKind::Image, None);
        p.insert_images(0, &[id], Template::Single);
        let file = dir.join("t.mvproj");
        save(&p, &file).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"pics/a.png\""));

        let loaded = load(&file).unwrap();
        assert_eq!(loaded.scenes, p.scenes);
        assert!(missing_media(&loaded).is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn old_files_get_defaults() {
        let p = from_json(r#"{"version":1,"scenes":[]}"#).unwrap();
        assert_eq!(p.settings.fps, 30);
    }
}

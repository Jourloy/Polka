//! Colours, icons and pins the user gives to files and folders, kept in `%APPDATA%\Polka\marks.json`.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

pub struct Marks {
    file: PathBuf,
    map: BTreeMap<PathBuf, Mark>,
}

impl Marks {
    /// A file that cannot be understood is set aside, not overwritten; the text says where.
    pub fn load(file: PathBuf) -> (Self, Option<String>) {
        let read = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        };
        let mut problem = None;
        let map = read.unwrap_or_else(|error| {
            let aside = file.with_extension("broken.json");
            let _ = std::fs::copy(&file, &aside);
            problem = Some(format!(
                "Marks could not be read ({error}). Copy: {}",
                aside.display()
            ));
            BTreeMap::new()
        });
        (Self { file, map }, problem)
    }

    pub fn get(&self, path: &Path) -> Option<&Mark> {
        self.map.get(path)
    }

    pub fn pinned(&self) -> impl Iterator<Item = (&PathBuf, &Mark)> {
        self.map.iter().filter(|(_, mark)| mark.pinned)
    }

    pub fn edit(&mut self, path: &Path, change: impl FnOnce(&mut Mark)) {
        let mut mark = self.map.remove(path).unwrap_or_default();
        change(&mut mark);
        if mark != Mark::default() {
            self.map.insert(path.to_path_buf(), mark);
        }
    }

    /// Carries the marks of a renamed or moved item, and of everything inside it, to the new path.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let inside: Vec<_> = self
            .map
            .keys()
            .filter(|p| p.starts_with(from))
            .cloned()
            .collect();
        for old in inside {
            if let Some(mark) = self.map.remove(&old) {
                let rest = old.strip_prefix(from).unwrap_or(Path::new(""));
                let new = if rest.as_os_str().is_empty() {
                    to.into()
                } else {
                    to.join(rest)
                };
                self.map.insert(new, mark);
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // A crash in the middle of writing must not leave half a file.
        let temp = self.file.with_extension("json.tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(&self.map)?)?;
        std::fs::rename(temp, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_survive_saving_and_moving() {
        let dir = std::env::temp_dir().join(format!("polka-marks-{}", std::process::id()));
        let file = dir.join("marks.json");
        let mut marks = Marks::load(file.clone()).0;
        marks.edit(Path::new(r"D:\a"), |m| m.color = Some(0xFFDF54));
        marks.edit(Path::new(r"D:\a\b"), |m| m.icon = Some("music".into()));
        marks.edit(Path::new(r"D:\ab"), |m| m.pinned = true);
        marks.moved(Path::new(r"D:\a"), Path::new(r"D:\new"));
        marks.save().unwrap();

        let mut marks = Marks::load(file.clone()).0;
        assert!(marks.get(Path::new(r"D:\a")).is_none());
        assert_eq!(
            marks.get(Path::new(r"D:\new")).unwrap().color,
            Some(0xFFDF54)
        );
        assert_eq!(
            marks.get(Path::new(r"D:\new\b")).unwrap().icon.as_deref(),
            Some("music")
        );
        assert_eq!(marks.pinned().count(), 1);
        marks.edit(Path::new(r"D:\new"), |m| m.color = None);
        assert!(marks.get(Path::new(r"D:\new")).is_none());

        std::fs::write(&file, "{broken").unwrap();
        assert!(Marks::load(file).1.is_some());
        assert_eq!(
            std::fs::read(dir.join("marks.broken.json")).unwrap(),
            b"{broken"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}

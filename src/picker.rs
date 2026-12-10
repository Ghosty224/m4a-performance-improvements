use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::stations::{self, Job};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Folder,
    Image,
}

pub struct Picker {
    kind: Kind,
    folder: Option<PathBuf>,
    lines: Vec<Line>,
    row: usize,
    moved: Instant,
}

#[derive(Clone, PartialEq)]
enum Line {
    Use,
    Folder(PathBuf),
    Image(PathBuf),
}

const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "bmp", "ico"];
const SETTLE: Duration = Duration::from_millis(200);
const LETTERS: u32 = 26;

impl Picker {
    pub fn new(kind: Kind, start: Option<PathBuf>) -> Picker {
        let mut picker = Picker { kind, folder: None, lines: Vec::new(), row: 0, moved: Instant::now() };
        picker.go(start.filter(|folder| folder.is_dir()), Path::new(""));
        picker
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn row(&self) -> usize {
        self.row
    }

    pub fn image(&self) -> Option<&Path> {
        match self.lines.get(self.row)? {
            Line::Image(path) if self.moved.elapsed() >= SETTLE => Some(path),
            _ => None,
        }
    }

    pub fn line(&self, at: usize) -> (String, String) {
        match &self.lines[at] {
            Line::Use if self.kind == Kind::Image => ("Use the ViceRadio logo".into(), String::new()),
            Line::Use => ("Use this folder".into(), self.count()),
            Line::Folder(path) => (name(path), "Folder".into()),
            Line::Image(path) => (name(path), String::new()),
        }
    }

    pub fn step(&mut self, by: isize) {
        self.row = self.row.saturating_add_signed(by).min(self.lines.len().saturating_sub(1));
        self.moved = Instant::now();
    }

    pub fn enter(&mut self, choose: bool) -> Option<PathBuf> {
        match self.lines.get(self.row)?.clone() {
            Line::Folder(path) => {
                self.go(Some(path), Path::new(""));
                None
            }
            _ if !choose => None,
            Line::Image(path) => Some(path),
            Line::Use if self.kind == Kind::Image => Some(PathBuf::new()),
            Line::Use => self.folder.clone(),
        }
    }

    pub fn leave(&mut self) -> bool {
        let Some(from) = self.folder.take() else {
            return false;
        };
        self.go(from.parent().map(PathBuf::from), &from);
        true
    }

    fn go(&mut self, folder: Option<PathBuf>, chosen: &Path) {
        self.lines = match &folder {
            Some(folder) => self.inside(folder),
            None => drives().into_iter().map(Line::Folder).collect(),
        };
        if self.kind == Kind::Image || folder.is_some() {
            self.lines.insert(0, Line::Use);
        }
        self.row = self.lines.iter().position(|line| *line == Line::Folder(chosen.into())).unwrap_or(0);
        self.moved = Instant::now();
        if let Some(folder) = folder.clone().filter(|_| self.kind == Kind::Folder) {
            stations::ask(Job::Count(folder));
        }
        self.folder = folder;
    }

    fn inside(&self, folder: &Path) -> Vec<Line> {
        let mut lines: Vec<Line> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with(['$', '.']))
            .filter_map(|entry| match entry.path() {
                path if path.is_dir() => Some(Line::Folder(path)),
                path if self.kind == Kind::Image && is_image(&path) => Some(Line::Image(path)),
                _ => None,
            })
            .collect();
        lines.sort_by_cached_key(|line| match line {
            Line::Image(path) => (true, name(path).to_lowercase()),
            Line::Folder(path) => (false, name(path).to_lowercase()),
            Line::Use => (false, String::new()),
        });
        lines
    }

    fn count(&self) -> String {
        match self.folder().and_then(stations::counted) {
            Some(1) => "1 song".into(),
            Some(songs) => format!("{songs} songs"),
            None => "Counting songs".into(),
        }
    }
}

fn is_image(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| IMAGES.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn drives() -> Vec<PathBuf> {
    let present = unsafe { GetLogicalDrives() };
    (0..LETTERS).filter(|letter| present >> letter & 1 != 0).map(|letter| PathBuf::from(format!("{}:\\", char::from(b'A' + letter as u8)))).collect()
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_opened_chosen_and_left() {
        let root = std::env::temp_dir().join("viceradio-picker-test");
        let inner = root.join("Inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(root.join("a.PNG"), "").unwrap();
        std::fs::write(root.join("b.txt"), "").unwrap();
        let mut picker = Picker::new(Kind::Folder, Some(root.clone()));
        assert_eq!(picker.len(), 2);
        picker.step(1);
        assert_eq!(picker.enter(true), None);
        assert_eq!(picker.enter(true), Some(inner));
        assert!(picker.leave());
        assert_eq!((picker.folder(), picker.row()), (Some(root.as_path()), 1));
        let mut images = Picker::new(Kind::Image, Some(root.clone()));
        assert_eq!(images.len(), 3);
        images.step(2);
        assert_eq!(images.enter(true), Some(root.join("a.PNG")));
    }
}

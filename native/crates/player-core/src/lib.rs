//! UI- and audio-device-independent local queue.
#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const SUPPORTED_EXTENSIONS: &[&str] = &["mp3", "m4a", "mp4", "aac", "flac", "ogg", "wav"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub path: PathBuf,
}

impl Track {
    pub fn title(&self) -> String {
        self.path
            .file_stem()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

pub fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            SUPPORTED_EXTENSIONS
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
}

#[derive(Debug, Default)]
pub struct Queue {
    tracks: Vec<Track>,
    seen: HashSet<PathBuf>,
    current: Option<usize>,
}

impl Queue {
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let mut count = 0;
        for path in paths {
            if supported(&path) && self.seen.insert(path.clone()) {
                self.tracks.push(Track { path });
                count += 1;
            }
        }
        count
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.tracks.len() {
            return false;
        }
        self.current = Some(index);
        true
    }

    pub fn next_index(&self) -> Option<usize> {
        match self.current {
            Some(index) => index.checked_add(1).filter(|n| *n < self.tracks.len()),
            None => (!self.tracks.is_empty()).then_some(0),
        }
    }

    pub fn previous_index(&self) -> Option<usize> {
        self.current.and_then(|index| index.checked_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_extensions_and_duplicates() {
        let mut queue = Queue::default();
        assert_eq!(
            queue.add(["a.MP3", "a.MP3", "b.flac", "notes.txt"].map(PathBuf::from)),
            2
        );
        assert_eq!(queue.tracks()[0].title(), "a");
        assert_eq!(queue.tracks()[1].title(), "b");
    }

    #[test]
    fn navigation_stops_at_bounds_and_invalid_selection_preserves_state() {
        let mut queue = Queue::default();
        assert_eq!(queue.next_index(), None);
        queue.add(["a.mp3", "b.wav"].map(PathBuf::from));
        assert_eq!(queue.next_index(), Some(0));
        assert!(queue.select(0));
        assert_eq!(queue.previous_index(), None);
        assert_eq!(queue.next_index(), Some(1));
        assert!(queue.select(1));
        assert_eq!(queue.next_index(), None);
        assert_eq!(queue.previous_index(), Some(0));
        assert!(!queue.select(99));
        assert_eq!(queue.current(), Some(1));
    }

    #[test]
    fn unicode_names_are_preserved() {
        let track = Track {
            path: PathBuf::from("Музыка - 音楽.flac"),
        };
        assert_eq!(track.title(), "Музыка - 音楽");
    }
}

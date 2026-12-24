//! Independent directory histories and virtualized selection models.
use filekong_core::Entry;
use std::{collections::BTreeSet, ops::Range, sync::Arc};

/// Distinguishes actions in the two halves of a split view.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub(crate) enum Side {
    /// The operating system filesystem.
    Local,
    /// The active connection.
    Remote,
}
/// Sort key. Directories stay before regular files in either direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Sort {
    /// Lexical order by filename.
    #[default]
    Name,
    /// File length in bytes.
    Size,
    /// Last change.
    Modified,
}
/// Navigation is committed only once the requested listing succeeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Navigation {
    /// Navigate to a new directory.
    Open,
    /// Visit the previous directory.
    Back,
    /// Visit the following directory.
    Forward,
    /// Keep history unchanged.
    Reload,
}
/// One file list. Indices point into immutable metadata, never cloned per frame.
#[derive(Default)]
pub(crate) struct Pane {
    /// Current folder displayed in the path field.
    pub path: String,
    /// Prior locations.
    pub past: Vec<String>,
    /// Locations for forward navigation.
    pub future: Vec<String>,
    /// Current committed listing.
    pub entries: Arc<Vec<Entry>>,
    /// Ordered row indexes after filtering.
    pub rows: Arc<Vec<usize>>,
    /// Selected entry indexes, independent of the visual order.
    pub selected: BTreeSet<usize>,
    /// Last clicked row for range selection.
    pub anchor: Option<usize>,
    /// Visible list offset in logical pixels.
    pub offset: f32,
    /// Filter within this directory.
    pub query: String,
    /// Current ordering.
    pub sort: Sort,
    /// Reverse the selected key only.
    pub descending: bool,
    /// Ignore late asynchronous navigation replies.
    pub request: u64,
    /// Ignore late filter results.
    pub revision: u64,
    /// Whether the list is being refreshed.
    pub busy: bool,
}
impl Pane {
    /// Updates the history stack and clears stale selection when names change.
    pub fn commit(&mut self, path: String, how: Navigation, entries: Arc<Vec<Entry>>) {
        let previous = std::mem::replace(&mut self.path, path);
        if previous != self.path && !previous.is_empty() {
            match how {
                Navigation::Open => {
                    self.past.push(previous);
                    self.future.clear();
                }
                Navigation::Back => {
                    self.past.pop();
                    self.future.push(previous);
                }
                Navigation::Forward => {
                    self.future.pop();
                    self.past.push(previous);
                }
                Navigation::Reload => {}
            }
        }
        self.busy = false;
        self.entries = entries;
        self.rows = Arc::default();
        self.selected.clear();
        self.anchor = None;
        if how != Navigation::Reload {
            self.query.clear();
            self.offset = 0.0;
        }
    }
    /// Selects a single item, toggles it, or extends to a range.
    pub fn select(&mut self, index: usize, toggle: bool, range: bool) {
        if !toggle {
            self.selected.clear();
        }
        if range
            && let Some(anchor) = self.anchor
            && let (Some(a), Some(b)) = (
                self.rows.iter().position(|i| *i == anchor),
                self.rows.iter().position(|i| *i == index),
            )
        {
            self.selected.extend(&self.rows[a.min(b)..=a.max(b)]);
        } else {
            if !self.selected.insert(index) {
                self.selected.remove(&index);
            }
            self.anchor = Some(index);
        }
    }
    /// Returns the selected item for single-file operations.
    pub fn one(&self) -> Option<&Entry> {
        if self.selected.len() == 1 {
            self.entries.get(*self.selected.first()?)
        } else {
            None
        }
    }
    /// Only instantiate on-screen rows plus overscan to absorb fast scrolling.
    pub fn visible(&self, height: f32, row: f32) -> Range<usize> {
        let count = self.rows.len();
        let start = ((self.offset / row) as usize).saturating_sub(8).min(count);
        start..(start + (height / row).ceil() as usize + 17).min(count)
    }
}

/// Computes the projection off the renderer thread, normalizing names just once.
pub(crate) fn project(
    entries: &[Entry],
    query: &str,
    hidden: bool,
    sort: Sort,
    descending: bool,
) -> Vec<usize> {
    let query = query.to_lowercase();
    let mut rows: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| hidden || !e.name.starts_with('.'))
        .filter_map(|(i, e)| {
            let key = e.name.to_lowercase();
            key.contains(&query).then_some((i, key))
        })
        .collect();
    rows.sort_unstable_by(|(a, ka), (b, kb)| {
        let (a, b) = (&entries[*a], &entries[*b]);
        let order = match sort {
            Sort::Name => ka.cmp(kb),
            Sort::Size => a.size.cmp(&b.size),
            Sort::Modified => a.modified.cmp(&b.modified),
        }
        .then_with(|| a.name.cmp(&b.name));
        b.directory
            .cmp(&a.directory)
            .then(if descending { order.reverse() } else { order })
    });
    rows.into_iter().map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    /// A hundred thousand items require fewer than fifty widgets in a normal window.
    fn large_directory() {
        let mut pane = Pane {
            rows: Arc::new((0..100_000).collect()),
            offset: 36.0 * 50_000.0,
            ..Default::default()
        };
        let visible = pane.visible(800.0, 36.0);
        assert!(visible.contains(&50_000) && visible.len() < 50);
        pane.select(50001, false, false);
        pane.select(50004, false, true);
        assert_eq!(pane.selected.len(), 4);
    }
    #[test]
    /// Folders precede files and hidden entries stay out of the selection.
    fn filtered_order() {
        let entries = [
            Entry {
                name: "abc".into(),
                ..Default::default()
            },
            Entry {
                name: "Cab".into(),
                directory: true,
                ..Default::default()
            },
            Entry {
                name: ".abc".into(),
                ..Default::default()
            },
        ];
        assert_eq!(project(&entries, "AB", false, Sort::Name, false), [1, 0]);
    }
}

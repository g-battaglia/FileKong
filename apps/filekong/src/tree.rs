//! Per-session outline of remote directories. Expanding a branch never navigates the file pane.
use filekong_core::{Entry, RemotePath};
use std::collections::{HashMap, HashSet};

/// Logical row height shared by virtualization and scrolling.
pub(crate) const HEIGHT: f32 = 29.;

/// Only expanded folders retain children. A pending read is identified independently of navigation.
#[derive(Default)]
struct Branch {
    /// Validated, non-link directories, including hidden ones.
    children: Vec<RemotePath>,
    /// Only this outstanding read may replace these children.
    pending: Option<u64>,
}

/// Cached projection: scrolling and pointer motion never re-sort or walk a server listing.
#[derive(Default)]
pub(crate) struct Tree {
    /// The absence of a key means the branch is collapsed.
    branches: HashMap<RemotePath, Branch>,
    /// Visible paths with their indentation depth, in display order.
    pub rows: Vec<(RemotePath, usize)>,
    /// Path whose ancestors must remain visible even when dot files are hidden.
    current: RemotePath,
}

impl Tree {
    /// The sidebar and the main pane share the first directory read.
    pub fn new(path: &RemotePath, entries: &[Entry], hidden: bool) -> Self {
        let mut tree = Self::default();
        tree.reveal(path, entries, hidden);
        tree
    }

    /// Reveal a deep starting folder without probing its potentially restricted ancestors.
    pub fn reveal(&mut self, path: &RemotePath, entries: &[Entry], hidden: bool) {
        self.current = path.clone();
        let mut child = path.clone();
        while !child.name().is_empty() {
            let parent = child.parent();
            let branch = self.branches.entry(parent.clone()).or_default();
            if !branch.children.contains(&child) {
                branch.children.push(child);
                branch
                    .children
                    .sort_by_cached_key(|p| p.name().to_lowercase());
            }
            child = parent;
        }
        self.replace(path, entries, hidden);
    }

    /// Replace a single listing; discard descendants which disappeared or became links.
    fn replace(&mut self, path: &RemotePath, entries: &[Entry], hidden: bool) {
        let mut children: Vec<_> = entries
            .iter()
            .filter(|e| e.directory && !e.link)
            .filter_map(|e| path.child(&e.name).ok())
            .collect();
        children.sort_by_cached_key(|p| p.name().to_lowercase());
        self.branches.insert(
            path.clone(),
            Branch {
                children,
                pending: None,
            },
        );
        self.project(hidden);
    }

    /// Rebuild a flat outline iteratively. Do not retain branches orphaned by a collapse.
    pub fn project(&mut self, hidden: bool) {
        let mut reachable = HashSet::new();
        self.rows.clear();
        let mut stack = vec![(RemotePath::default(), 0)];
        while let Some((path, depth)) = stack.pop() {
            if let Some(branch) = self.branches.get(&path) {
                reachable.insert(path.clone());
                for child in branch.children.iter().rev() {
                    if !hidden
                        && child.name().starts_with('.')
                        && child != &self.current
                        && !self
                            .current
                            .as_str()
                            .strip_prefix(child.as_str())
                            .is_some_and(|tail| tail.starts_with('/'))
                    {
                        continue;
                    }
                    stack.push((child.clone(), depth + 1));
                }
            }
            self.rows.push((path, depth));
        }
        self.branches.retain(|path, _| reachable.contains(path));
    }

    /// Whether a disclosure arrow points down.
    pub fn expanded(&self, path: &RemotePath) -> bool {
        self.branches.contains_key(path)
    }

    /// Whether this branch is waiting for its own directory request.
    pub fn loading(&self, path: &RemotePath) -> bool {
        self.branches.get(path).is_some_and(|b| b.pending.is_some())
    }

    /// Close a branch and invalidate all reads below it.
    pub fn collapse(&mut self, path: &RemotePath, hidden: bool) {
        self.branches.remove(path);
        self.project(hidden);
    }

    /// Start a read without discarding visible children while refreshing.
    pub fn start(&mut self, path: &RemotePath, token: u64) {
        self.branches.entry(path.clone()).or_default().pending = Some(token);
    }

    /// Reject stale completions after a collapse, a newer read, or navigation.
    pub fn finish(
        &mut self,
        path: &RemotePath,
        token: u64,
        result: Result<&[Entry], String>,
        hidden: bool,
    ) -> Result<(), String> {
        if self.branches.get(path).and_then(|b| b.pending) != Some(token) {
            return Ok(());
        }
        match result {
            Ok(entries) => self.replace(path, entries, hidden),
            Err(error) => {
                self.collapse(path, hidden);
                return Err(error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sample directory, not a real filesystem path.
    fn folder(name: &str) -> Entry {
        Entry {
            name: name.into(),
            directory: true,
            ..Default::default()
        }
    }

    /// Opening nested folders must not require listing root, follow links, or expose hidden siblings.
    #[test]
    fn deep_start_and_filter() {
        let path = RemotePath::try_from("/home/.work/photos".to_string()).unwrap();
        let entries = [
            folder("Z"),
            folder("a"),
            folder(".cache"),
            Entry {
                link: true,
                ..folder("link")
            },
            Entry::default(),
        ];
        let mut tree = Tree::new(&path, &entries, false);
        assert_eq!(
            tree.rows.iter().map(|(p, _)| p.name()).collect::<Vec<_>>(),
            ["", "home", ".work", "photos", "a", "Z"]
        );
        tree.project(true);
        assert_eq!(tree.rows.len(), 7);
    }

    /// An out-of-order reply cannot resurrect a closed branch or overwrite a newer expansion.
    #[test]
    fn collapse_cancels_descendants() {
        let root = RemotePath::default();
        let a = root.child("a").unwrap();
        let mut tree = Tree::new(&root, &[folder("a")], false);
        tree.start(&a, 1);
        tree.collapse(&a, false);
        tree.start(&a, 2);
        tree.finish(&a, 1, Ok(&[folder("stale")]), false).unwrap();
        assert!(tree.loading(&a));
        tree.finish(&a, 2, Ok(&[folder("child")]), false).unwrap();
        assert_eq!(tree.rows[2].0.name(), "child");
        tree.collapse(&root, false);
        assert_eq!(tree.rows.len(), 1);
        assert!(!tree.expanded(&a));
    }
}

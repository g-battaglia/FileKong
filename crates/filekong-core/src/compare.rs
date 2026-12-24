//! Conservative folder comparison. A size match is not a content checksum.
use crate::{Direction, Entry, Error, Result, checked_name, collision_key};
use std::collections::BTreeMap;

/// A preview row. Only absent, unambiguous names can be copied automatically.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comparison {
    /// A single regular file or directory absent from the opposite side.
    Missing(Direction, Entry),
    /// Existing resources requiring manual reconciliation.
    Review(String),
    /// Equal directory names suitable for recursive traversal.
    Directory(String),
}

/// Compares one level without following symlinks or inferring deletion intent.
///
/// # Errors
/// Refuses ambiguous case or Unicode collisions before scheduling any copies.
pub fn compare(local: &[Entry], remote: &[Entry]) -> Result<Vec<Comparison>> {
    let mut pairs = BTreeMap::<String, [Option<&Entry>; 2]>::new();
    for (side, entries) in [local, remote].into_iter().enumerate() {
        for entry in entries {
            let key = collision_key(checked_name(&entry.name)?);
            if pairs.entry(key).or_default()[side].replace(entry).is_some() {
                return Err(Error::Conflict(entry.name.clone()));
            }
        }
    }
    let mut rows = Vec::new();
    for pair in pairs.into_values() {
        let row = match pair {
            [Some(a), Some(b)]
                if a.name == b.name && !a.link && !b.link && a.directory && b.directory =>
            {
                Comparison::Directory(a.name.clone())
            }
            [Some(a), Some(b)] if a == b && !a.link && a.size.is_some() && a.modified.is_some() => {
                continue;
            }
            [Some(a), None] if !a.link => Comparison::Missing(Direction::Upload, a.clone()),
            [None, Some(b)] if !b.link => Comparison::Missing(Direction::Download, b.clone()),
            [Some(e), _] | [_, Some(e)] => Comparison::Review(e.name.clone()),
            [None, None] => continue,
        };
        rows.push(row);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    /// A case-only difference is not a safe opportunity to overwrite a file.
    fn safe_preview() -> Result<()> {
        let file = |name: &str| Entry {
            name: name.into(),
            ..Default::default()
        };
        let rows = compare(&[file("A"), file("b")], &[file("a"), file("c")])?;
        assert!(matches!(
            rows.as_slice(),
            [
                Comparison::Review(_),
                Comparison::Missing(Direction::Upload, _),
                Comparison::Missing(Direction::Download, _)
            ]
        ));
        assert!(compare(&[file("A"), file("a")], &[]).is_err());
        Ok(())
    }
}

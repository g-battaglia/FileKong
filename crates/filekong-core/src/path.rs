//! Validate components before joining a server-supplied name to a local path.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

/// Returns one name that cannot change directories or inject an FTP command.
///
/// # Errors
/// Rejects traversal components, separators, empty names and control characters.
pub fn checked_name(name: &str) -> Result<&str> {
    if matches!(name, "" | "." | "..")
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        Err(Error::Invalid("Nome file non sicuro o non valido"))
    } else {
        Ok(name)
    }
}

/// Groups names that might refer to the same file on a case-insensitive disk.
pub fn collision_key(name: &str) -> String {
    name.nfc().flat_map(char::to_lowercase).collect()
}

/// Absolute POSIX-style path with no traversal components, including on restore.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct RemotePath(String);

impl Default for RemotePath {
    /// Uses the root of the configured namespace.
    fn default() -> Self {
        Self("/".into())
    }
}
impl TryFrom<String> for RemotePath {
    type Error = Error;
    /// Validates each component rather than normalizing away `..`.
    fn try_from(value: String) -> Result<Self> {
        let mut components = Vec::new();
        for part in value.split('/').filter(|x| !x.is_empty()) {
            components.push(checked_name(part)?);
        }
        Ok(Self(format!("/{}", components.join("/"))))
    }
}
impl RemotePath {
    /// Returns the protocol representation.
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Returns the last component, empty for the root.
    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or_default()
    }
    /// Returns the parent, saturating at the root.
    pub fn parent(&self) -> Self {
        self.0
            .rsplit_once('/')
            .filter(|(p, _)| !p.is_empty())
            .map(|(p, _)| Self(p.into()))
            .unwrap_or_default()
    }
    /// Appends one child to the current folder.
    ///
    /// # Errors
    /// Refuses names that might escape the current folder.
    pub fn child(&self, name: &str) -> Result<Self> {
        Ok(Self(format!(
            "{}/{}",
            self.0.trim_end_matches('/'),
            checked_name(name)?
        )))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    /// Network names must never change the local destination directory.
    fn unsafe_names() {
        for name in ["", ".", "..", "../a", "dir/file", "a\\b", "a\r\nQUIT", "\0"] {
            assert!(RemotePath::default().child(name).is_err());
        }
        assert!(RemotePath::try_from("/a/../x".to_owned()).is_err());
        assert_eq!(collision_key("É"), collision_key("e\u{301}"));
    }
}

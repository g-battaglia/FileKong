//! Directory-scoped commands for the sidebar, breadcrumb bar and both file panes.
use super::*;
use filekong_core::checked_name;

#[cfg(test)]
pub(super) mod tests;

/// Explicit destination, never derived from the current selection after a dialog opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Folder {
    /// Absolute directory from the local pane.
    Local(PathBuf),
    /// Validated path on the active server.
    Remote(RemotePath),
}

impl Folder {
    /// Take a snapshot of a loaded directory, not a pending navigation request.
    pub fn from_pane(side: Side, pane: &Pane) -> Option<Self> {
        if pane.path.is_empty() {
            return None;
        }
        match side {
            Side::Remote => RemotePath::try_from(pane.path.clone())
                .ok()
                .map(Self::Remote),
            Side::Local => Some(Self::Local(PathBuf::from(&pane.path))),
        }
    }

    /// Resolve a real directory row without following aliases or accepting traversal.
    pub fn child(&self, entry: &Entry) -> Option<Self> {
        if !entry.directory || entry.link {
            return None;
        }
        let name = checked_name(&entry.name).ok()?;
        match self {
            Self::Local(p) => Some(Self::Local(p.join(name))),
            Self::Remote(p) => p.child(name).ok().map(Self::Remote),
        }
    }

    /// The pane affected by the action.
    pub fn side(&self) -> Side {
        match self {
            Self::Local(_) => Side::Local,
            Self::Remote(_) => Side::Remote,
        }
    }

    /// Display and clipboard path for this exact folder.
    pub fn path(&self) -> &str {
        match self {
            Self::Local(p) => p.to_str().unwrap_or_default(),
            Self::Remote(p) => p.as_str(),
        }
    }

    /// S3 has virtual prefixes rather than empty folders.
    pub fn supports_creation(&self, profile: &Profile) -> bool {
        self.side() == Side::Local || profile.protocol != Protocol::S3
    }

    /// Only create a single new component. Never silently accept an existing directory.
    async fn create(&self, name: &str, access: &Access) -> Result<(), Error> {
        checked_name(name)?;
        match self {
            Self::Local(path) => {
                if !path.is_absolute() || !tokio::fs::symlink_metadata(path).await?.is_dir() {
                    return Err(Error::Invalid("Cartella locale non disponibile"));
                }
                tokio::fs::create_dir(path.join(name)).await?;
                Ok(())
            }
            Self::Remote(path) => {
                let mut session = Session::connect(&access.profile, &access.secret).await?;
                session.mkdir(&path.child(name)?).await
            }
        }
    }
}

impl App {
    /// Bring the highlighted node into view after a jump or tab switch.
    pub(super) fn reveal_current(&mut self) -> Task<Message> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Task::none();
        };
        let index = tab
            .tree
            .rows
            .iter()
            .position(|(path, _)| path.as_str() == tab.pane.path)
            .unwrap_or(0);
        let top = index as f32 * tree::HEIGHT;
        // Leave two rows above the current folder for its parent and neighboring branches.
        let visible = (self.size.height - 350.).max(3. * tree::HEIGHT);
        if self.tree_offset <= top && top + tree::HEIGHT <= self.tree_offset + visible {
            return Task::none();
        }
        self.tree_offset = (top - 2. * tree::HEIGHT).max(0.);
        operation::scroll_to(
            "folder-tree",
            iced::widget::scrollable::AbsoluteOffset {
                x: 0.,
                y: self.tree_offset,
            },
        )
    }

    /// Reuse the open directory if possible. Other branches are fetched only on demand.
    pub(super) fn toggle_branch(&mut self, path: RemotePath) -> Task<Message> {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return Task::none();
        };
        if tab.tree.expanded(&path) {
            tab.tree.collapse(&path, self.settings.hidden);
        } else if path.as_str() == tab.pane.path {
            tab.tree
                .reveal(&path, &tab.pane.entries, self.settings.hidden);
        } else {
            return self.read_branch(self.active, path);
        }
        Task::none()
    }

    /// The shared listing connection serializes requests without changing the browser history.
    fn read_branch(&mut self, index: usize, path: RemotePath) -> Task<Message> {
        let token = self.token();
        let tab = &mut self.tabs[index];
        tab.tree.start(&path, token);
        let id = tab.id;
        let access = tab.access.clone();
        let target = path.clone();
        Task::perform(
            async move {
                access
                    .list(&target)
                    .await
                    .map(Arc::new)
                    .map_err(|e| e.to_string())
            },
            move |result| Message::Children(id, token, path.clone(), result),
        )
    }

    /// Apply an expansion only to the originating tab, even after the user switched servers.
    pub(super) fn children(
        &mut self,
        id: u64,
        token: u64,
        path: RemotePath,
        result: Result<Arc<Vec<Entry>>, String>,
    ) -> Task<Message> {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            let entries = result
                .as_ref()
                .map(|files| files.as_slice())
                .map_err(Clone::clone);
            if let Err(error) = tab.tree.finish(&path, token, entries, self.settings.hidden) {
                return self.warn(format!("{}: {error}", path.as_str()));
            }
        }
        Task::none()
    }

    /// Keep the dialog bound to the clicked folder even if the main pane changes.
    pub(super) fn new_folder(&mut self, folder: Folder) -> Task<Message> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Task::none();
        };
        if !folder.supports_creation(&tab.access.profile) {
            return self.warn("S3 crea un prefisso quando carichi il primo oggetto");
        }
        self.focus = folder.side();
        self.folder = Some((tab.id, folder));
        self.page = Page::Action(Action::Folder);
        self.value.clear();
        self.notice = None;
        operation::focus("action")
    }

    /// Validate the submitted name before sending any network request.
    pub(super) fn confirm_folder(&mut self) -> Task<Message> {
        let Some((id, parent)) = &self.folder else {
            return Task::none();
        };
        let Some(tab) = self.tabs.get(self.active).filter(|t| t.id == *id) else {
            return self.warn("Sessione cambiata: operazione annullata");
        };
        if self.value.trim().is_empty() || checked_name(&self.value).is_err() {
            return self.warn("Inserisci un nome valido senza separatori di percorso");
        }
        if self.pane(parent.side()).is_some_and(|p| {
            p.path == parent.path() && p.entries.iter().any(|e| e.name == self.value)
        }) {
            return self.warn("Esiste già un elemento con questo nome");
        }
        let id = *id;
        let access = tab.access.clone();
        let folder = parent.clone();
        let target = folder.clone();
        let name = std::mem::take(&mut self.value);
        self.folder = None;
        self.page = Page::Files;
        self.notice = None;
        Task::perform(
            async move {
                target
                    .create(&name, &access)
                    .await
                    .map_err(|e| e.to_string())
            },
            move |result| Message::Created(id, folder.clone(), result),
        )
    }

    /// A creation in a different branch updates that branch, not the current directory.
    pub(super) fn created(
        &mut self,
        id: u64,
        folder: Folder,
        result: Result<(), String>,
    ) -> Task<Message> {
        if let Err(error) = result {
            return self.warn(error);
        }
        if let Folder::Remote(path) = &folder {
            let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
                return Task::none();
            };
            if self.tabs[index].pane.path != path.as_str() {
                return self.read_branch(index, path.clone());
            }
        }
        self.refresh_folder(folder.side(), id, folder.path())
    }
}

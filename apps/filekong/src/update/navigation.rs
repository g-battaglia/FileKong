//! Directory effects, history and keyboard navigation.
use super::*;
use keyboard::{Key, key::Named};
use std::path::Path;

impl App {
    /// Resolves a pane without assuming an active session on first launch.
    pub(crate) fn pane(&self, side: Side) -> Option<&Pane> {
        match side {
            Side::Local => Some(&self.local),
            Side::Remote => self.tabs.get(self.active).map(|t| &t.pane),
        }
    }
    /// Resolves the active pane for a user gesture.
    pub(super) fn pane_mut(&mut self, side: Side) -> Option<&mut Pane> {
        match side {
            Side::Local => Some(&mut self.local),
            Side::Remote => self.tabs.get_mut(self.active).map(|t| &mut t.pane),
        }
    }
    /// Applies only preferences, never profile or queue data.
    pub(super) fn configure(&mut self, key: OptionKey) -> Task<Message> {
        let s = &mut self.settings;
        match key {
            OptionKey::Compact => s.compact = !s.compact,
            OptionKey::Sidebar => s.sidebar = !s.sidebar,
            OptionKey::Dates => s.dates = !s.dates,
            OptionKey::Sizes => s.sizes = !s.sizes,
            OptionKey::Hidden => s.hidden = !s.hidden,
            OptionKey::Queue => s.queue = !s.queue,
            OptionKey::Reset => *s = Settings::default(),
            OptionKey::Theme(value) => s.theme = value,
            OptionKey::Panel(panel) => s.panel = panel,
            OptionKey::Split(width) => s.split = width,
            OptionKey::Limit(limit) => s.bandwidth = limit,
            OptionKey::Parallel(count) => s.parallel = count,
        }
        if self.settings.panel != Panel::Split {
            self.focus = Side::Remote;
        }
        let mut tasks = vec![self.save(false), self.init_local()];
        if matches!(key, OptionKey::Reset | OptionKey::Hidden) {
            for tab in &mut self.tabs {
                tab.pane.selected.clear();
                tab.tree.project(self.settings.hidden);
            }
            self.local.selected.clear();
            let active = self.active;
            for idx in 0..self.tabs.len() {
                self.active = idx;
                tasks.push(self.project(Side::Remote));
            }
            self.active = active;
            tasks.push(self.project(Side::Local));
        }
        if matches!(key, OptionKey::Parallel(_)) {
            tasks.push(self.schedule());
        }
        Task::batch(tasks)
    }
    /// Does not read the user's home folder unless split view was explicitly enabled.
    pub(super) fn init_local(&mut self) -> Task<Message> {
        if self.settings.panel == Panel::Split
            && self.local.path.is_empty()
            && !self.local.busy
            && let Some(base) = directories::BaseDirs::new()
        {
            return self.navigate(
                Side::Local,
                Navigation::Open,
                base.home_dir().display().to_string(),
            );
        }
        Task::none()
    }
    /// Builds an immutable projection off-thread and rejects late results by ID.
    pub(super) fn project(&mut self, side: Side) -> Task<Message> {
        let token = self.token();
        let hidden = self.settings.hidden;
        let Some(p) = self.pane_mut(side) else {
            return Task::none();
        };
        p.revision = token;
        let (entries, query, sort, reverse) =
            (p.entries.clone(), p.query.clone(), p.sort, p.descending);
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    browser::project(&entries, &query, hidden, sort, reverse)
                })
                .await
            },
            move |result| match result {
                Ok(rows) => Message::Projected(token, Arc::new(rows)),
                Err(e) => Message::Saved(Err(e.to_string())),
            },
        )
    }
    /// Refresh a named folder after a mutation without interrupting unrelated navigation.
    pub(super) fn refresh_folder(&mut self, side: Side, id: u64, folder: &str) -> Task<Message> {
        let active = self.active;
        if side == Side::Remote {
            let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
                return Task::none();
            };
            self.active = index;
        }
        let task = if self.pane(side).is_some_and(|p| p.path == folder && !p.busy) {
            self.reload(side)
        } else {
            Task::none()
        };
        self.active = active;
        task
    }
    /// Refreshes the visible directory after a mutation.
    pub(super) fn reload(&mut self, side: Side) -> Task<Message> {
        self.navigate(side, Navigation::Reload, String::new())
    }
    /// Resolves the desired path without modifying history on a failed listing.
    pub(super) fn navigate(&mut self, side: Side, how: Navigation, path: String) -> Task<Message> {
        let token = self.token();
        let Some(pane) = self.pane_mut(side) else {
            return Task::none();
        };
        let path = match how {
            Navigation::Back => pane.past.last().cloned(),
            Navigation::Forward => pane.future.last().cloned(),
            Navigation::Reload => Some(pane.path.clone()),
            Navigation::Open => Some(path),
        };
        let Some(path) = path.filter(|s| !s.is_empty()) else {
            return Task::none();
        };
        pane.request = token;
        pane.busy = true;
        let access = self.tabs.get(self.active).map(|tab| tab.access.clone());
        let target = path.clone();
        Task::perform(
            async move {
                match side {
                    Side::Local => local_list(Path::new(&target)).await,
                    Side::Remote => {
                        let access = access.ok_or(Error::Invalid("Nessuna connessione"))?;
                        access.list(&RemotePath::try_from(target)?).await
                    }
                }
            },
            move |result: Result<Vec<Entry>, Error>| {
                Message::Listed(
                    token,
                    path.clone(),
                    how,
                    result.map(Arc::new).map_err(|e| e.to_string()),
                )
            },
        )
    }
    /// Commits only the latest listing of the original pane, even after switching tabs.
    pub(super) fn listed(
        &mut self,
        token: u64,
        path: String,
        how: Navigation,
        result: Result<Arc<Vec<Entry>>, String>,
    ) -> Task<Message> {
        let old = self.active;
        let side = if self.local.request == token {
            Side::Local
        } else if let Some(index) = self.tabs.iter().position(|t| t.pane.request == token) {
            self.active = index;
            Side::Remote
        } else {
            return Task::none();
        };
        let Some(pane) = self.pane_mut(side) else {
            return Task::none();
        };
        pane.busy = false;
        let task = match result {
            Err(e) => self.warn(e),
            Ok(files) => {
                pane.commit(path, how, files);
                if side == Side::Remote {
                    let tab = &mut self.tabs[self.active];
                    if let Ok(folder) = RemotePath::try_from(tab.pane.path.clone()) {
                        tab.tree
                            .reveal(&folder, &tab.pane.entries, self.settings.hidden);
                    }
                }
                let project = self.project(side);
                if how == Navigation::Reload || old != self.active {
                    project
                } else {
                    let reveal = if side == Side::Remote {
                        self.reveal_current()
                    } else {
                        Task::none()
                    };
                    Task::batch([project, reset_scroll(side), reveal])
                }
            }
        };
        self.active = old;
        task
    }
    /// Opens directories only. Links are not transparently followed.
    pub(super) fn open(&mut self, side: Side, index: usize) -> Task<Message> {
        let Some(pane) = self.pane(side) else {
            return Task::none();
        };
        let Some(item) = pane.entries.get(index) else {
            return Task::none();
        };
        if item.link {
            return self.warn("Collegamento simbolico: apertura automatica disattivata");
        }
        if !item.directory {
            return if side == Side::Remote {
                self.configure(OptionKey::Panel(Panel::Info))
            } else {
                Task::none()
            };
        }
        let path = if side == Side::Local {
            Path::new(&pane.path).join(&item.name).display().to_string()
        } else {
            match RemotePath::try_from(pane.path.clone()).and_then(|p| p.child(&item.name)) {
                Ok(p) => p.as_str().to_owned(),
                Err(e) => return self.warn(e),
            }
        };
        self.navigate(side, Navigation::Open, path)
    }
    /// Adds or removes a folder without navigating away from the current listing.
    pub(super) fn bookmark(&mut self, path: RemotePath) -> Task<Message> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Task::none();
        };
        let value = storage::Bookmark {
            server: tab.access.profile.id(),
            path,
        };
        if let Some(i) = self.library.bookmarks.iter().position(|b| b == &value) {
            self.library.bookmarks.remove(i);
        } else {
            self.library.bookmarks.push(value);
        }
        self.save(false)
    }
    /// Never sends a saved path to a different server.
    pub(super) fn favorite(&mut self, index: usize) -> Task<Message> {
        let Some(bookmark) = self.library.bookmarks.get(index).cloned() else {
            return Task::none();
        };
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.access.profile.id() == bookmark.server)
        {
            self.active = i;
            self.page = Page::Files;
            return self.navigate(
                Side::Remote,
                Navigation::Open,
                bookmark.path.as_str().to_owned(),
            );
        }
        let Some(i) = self
            .library
            .profiles
            .iter()
            .position(|p| p.id() == bookmark.server)
        else {
            return self.warn("Profilo non disponibile");
        };
        let task = self.form(Some(i));
        self.form.path = bookmark.path.as_str().to_owned();
        task
    }
    /// Only an explicit confirmation can mutate the selected remote resource.
    pub(super) fn confirm(&mut self) -> Task<Message> {
        let Page::Action(action) = self.page else {
            return Task::none();
        };
        if action == Action::Folder {
            return self.confirm_folder();
        }
        if let Action::Delete(side) = action {
            return self.confirm_removal(side);
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return Task::none();
        };
        if action == Action::Path {
            let Ok(path) = RemotePath::try_from(self.value.clone()) else {
                return self.warn("Percorso non valido");
            };
            self.page = Page::Files;
            return self.navigate(Side::Remote, Navigation::Open, path.as_str().into());
        }
        let Ok(parent) = RemotePath::try_from(tab.pane.path.clone()) else {
            return self.warn("Percorso non valido");
        };
        let entry = tab.pane.one().cloned();
        let id = tab.id;
        let access = tab.access.clone();
        let value = self.value.clone();
        if parent.child(&value).is_err() || tab.pane.entries.iter().any(|e| e.name == value) {
            return self.warn("Nome già presente o non valido");
        }
        self.page = Page::Files;
        Task::perform(
            async move {
                let mut session = Session::connect(&access.profile, &access.secret).await?;
                let entry = entry.ok_or(Error::Invalid("Seleziona un elemento"))?;
                let path = parent.child(&entry.name)?;
                session.rename(&path, &parent.child(&value)?).await
            },
            move |result: Result<(), Error>| {
                Message::Changed(id, result.map_err(|e| e.to_string()))
            },
        )
    }
    /// Handles only keyboard events not consumed by a text field.
    pub(super) fn event(&mut self, event: iced::Event) -> Task<Message> {
        match event {
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                self.pointer = position
            }
            iced::Event::Window(window::Event::Resized(size)) => {
                self.size = size;
                self.menu = None;
            }
            iced::Event::Window(window::Event::Unfocused) => {
                self.menu = None;
                self.modifiers = keyboard::Modifiers::default();
            }
            iced::Event::Window(window::Event::FileDropped(file)) if self.page == Page::Files => {
                if let Some(tab) = self.tabs.get(self.active)
                    && let Ok(path) = RemotePath::try_from(tab.pane.path.clone())
                {
                    return self.upload(tab.id, path, vec![file]);
                }
            }
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => self.modifiers = m,
            iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                if self.menu.take().is_some() {
                    return Task::none();
                }
                if key == Key::Named(Named::Tab) {
                    return if modifiers.shift() {
                        operation::focus_previous()
                    } else {
                        operation::focus_next()
                    };
                }
                if key == Key::Named(Named::Escape) {
                    return self.update(Message::Back);
                }
                if self.page != Page::Files {
                    return Task::none();
                }
                let side = self.focus;
                match key.as_ref() {
                    Key::Character("f" | "F") if modifiers.command() && modifiers.shift() => {
                        return self.update(Message::ShowTool(tools::Inspect::Search));
                    }
                    Key::Character("f") if modifiers.command() => {
                        return operation::focus("search");
                    }
                    Key::Character("n" | "N") if modifiers.command() && modifiers.shift() => {
                        if let Some(folder) = self
                            .pane(side)
                            .and_then(|pane| folders::Folder::from_pane(side, pane))
                        {
                            return self.new_folder(folder);
                        }
                    }
                    Key::Character("n") if modifiers.command() => return self.form(None),
                    Key::Character("r") if modifiers.command() => return self.reload(side),
                    Key::Character("l") if modifiers.command() => {
                        return self.update(Message::Action(Action::Path));
                    }
                    Key::Character("a") if modifiers.command() => {
                        if let Some(p) = self.pane_mut(side) {
                            p.selected = p.rows.iter().copied().collect();
                        }
                    }
                    Key::Named(Named::Enter) => {
                        if let Some(i) = self.pane(side).and_then(|p| p.anchor) {
                            return self.open(side, i);
                        }
                    }
                    Key::Named(Named::ArrowUp | Named::ArrowDown) => {
                        if let Some(p) = self.pane(side) {
                            let current = p.rows.iter().position(|i| Some(*i) == p.anchor);
                            let n = if key == Key::Named(Named::ArrowUp) {
                                current.unwrap_or(0).saturating_sub(1)
                            } else {
                                current.map_or(0, |n| n + 1)
                            };
                            if let Some(i) = p.rows.get(n) {
                                return self.update(Message::Select(side, *i));
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Task::none()
    }
}

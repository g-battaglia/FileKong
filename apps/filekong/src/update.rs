//! Routes desktop intents to asynchronous, request-scoped effects.
use super::*;
use filekong_core::{Error, Job, Progress};
use filekong_providers::{Session, Transfer, local_list};
use iced::widget::operation;
use tokio::sync::watch;

pub(crate) mod folders;
mod jobs;
mod navigation;
pub(crate) mod removal;
pub(crate) mod tools;

impl App {
    /// Issues a process-unique identifier, including across closed tabs.
    fn token(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
    /// Displays a nonblocking diagnostic.
    fn warn(&mut self, text: impl ToString) -> Task<Message> {
        self.notice = Some(text.to_string());
        Task::none()
    }
    /// Serializes an immutable snapshot, never a password or a live overwrite decision.
    fn save(&mut self, exit: bool) -> Task<Message> {
        if self.loading {
            return Task::none();
        }
        let Some(store) = self.store.clone() else {
            return if exit { iced::exit() } else { Task::none() };
        };
        let revision = self.token();
        let mut data = self.library.clone();
        data.pending = self
            .jobs
            .iter()
            .filter(|j| j.pending())
            .map(|j| j.job.clone())
            .collect();
        let settings = self.settings.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    store
                        .save(revision, &data, &settings)
                        .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())?
            },
            if exit {
                Message::Flushed
            } else {
                Message::Saved
            },
        )
    }
    /// Chooses a profile without connecting or sending credentials automatically.
    fn form(&mut self, index: Option<usize>) -> Task<Message> {
        self.page = Page::Connect;
        self.notice = None;
        let profile = index
            .and_then(|i| self.library.profiles.get(i))
            .cloned()
            .unwrap_or_default();
        let token = self.token();
        let id = profile.id();
        self.form = Form {
            selected: index.map(|_| id.clone()),
            port: profile.port.to_string(),
            address: profile.host.clone(),
            path: profile.folder.as_str().into(),
            profile,
            token,
            ..Default::default()
        };
        if index.is_some() {
            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || storage::password(&id))
                        .await
                        .ok()
                        .flatten()
                },
                move |secret| Message::Password(token, secret),
            )
        } else {
            operation::focus("address")
        }
    }
    /// Validates changes before connection. Edits invalidate any pending identity challenge.
    fn edit(&mut self, field: Field, value: String) {
        if self.form.busy {
            return;
        }
        let token = self.token();
        let form = &mut self.form;
        form.pin = None;
        form.token = token;
        match field {
            Field::Address => {
                form.address = value;
                form.insecure = false;
                form.secret.clear();
                form.profile.fingerprint = None;
                form.profile.ca = None;
                form.profile.key = None;
                if form.address.contains("://") {
                    let mut p = form.profile.clone();
                    if p.address(&form.address).is_ok() {
                        form.address = p.host.clone();
                        form.port = p.port.to_string();
                        form.path = p.folder.as_str().into();
                        form.profile = p;
                    }
                }
            }
            Field::Port => {
                form.port = value;
                form.secret.clear();
                form.profile.fingerprint = None;
            }
            Field::User => {
                form.profile.user = value;
                form.secret.clear();
            }
            Field::Secret => form.secret = value,
            Field::Path => form.path = value,
            Field::Bucket => form.profile.bucket = value,
            Field::Region => form.profile.region = value,
            Field::Value => self.value = value,
        }
    }
    /// Validates a settings-only snapshot, without opening a network connection.
    fn draft(&self) -> Result<Profile, Error> {
        let mut profile = self.form.profile.clone();
        let port = self
            .form
            .port
            .parse::<u16>()
            .map_err(|_| Error::Invalid("Porta non valida"))?;
        profile.port = port;
        let address = if self.form.address.parse::<std::net::Ipv6Addr>().is_ok() {
            format!("[{}]", self.form.address)
        } else {
            self.form.address.clone()
        };
        profile.address(&address)?;
        if !address.contains("://") {
            profile.folder = RemotePath::try_from(self.form.path.clone())?;
        }
        // Re-entering a previously saved host must not bypass its SSH pin.
        if profile.protocol == Protocol::Sftp
            && let Some(pin) = self
                .library
                .profiles
                .iter()
                .find(|saved| {
                    saved.protocol == profile.protocol
                        && saved.host.eq_ignore_ascii_case(&profile.host)
                        && saved.port == profile.port
                })
                .and_then(|saved| saved.fingerprint.clone())
        {
            profile.fingerprint = Some(pin);
        }
        Ok(profile)
    }
    /// Only explicit submission can initiate login. Return never accepts a host key.
    fn connect(&mut self) -> Task<Message> {
        if self.form.busy || self.loading || self.form.pin.is_some() {
            return Task::none();
        }
        let profile = match self.draft() {
            Ok(p) => p,
            Err(e) => return self.warn(e),
        };
        if profile.protocol.insecure() && !self.form.insecure {
            return self.warn("Conferma l’invio in chiaro o seleziona un protocollo cifrato.");
        }
        let token = self.token();
        self.form.profile = profile.clone();
        self.form.token = token;
        self.form.busy = true;
        self.notice = None;
        let access = Access {
            profile,
            secret: self.form.secret.clone().into(),
            browser: Arc::default(),
        };
        let worker = access.clone();
        Task::perform(
            async move {
                let result = worker.list(&worker.profile.folder).await;
                result.map(Arc::new).map_err(|e| match e {
                    Error::Fingerprint(pin) => Failure::Pin(pin),
                    other => Failure::Other(other.to_string()),
                })
            },
            move |result| Message::Connected(token, access.clone(), result),
        )
    }
    /// Adds a verified endpoint, leaving the password out of the profile store.
    fn connected(
        &mut self,
        token: u64,
        access: Access,
        result: Result<Arc<Vec<Entry>>, Failure>,
    ) -> Task<Message> {
        if token != self.form.token || self.page != Page::Connect {
            return Task::none();
        }
        self.form.busy = false;
        let entries = match result {
            Ok(entries) => entries,
            Err(Failure::Other(e)) => return self.warn(e),
            Err(Failure::Pin(pin)) => {
                self.form.pin = Some(pin);
                return Task::none();
            }
        };
        let profile = access.profile.clone();
        let id = profile.id();
        self.form.secret.clear();
        let remember = if self.form.remember && !access.secret.is_empty() {
            let secret = access.secret.clone();
            let key = id.clone();
            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || storage::remember(&key, &secret))
                        .await
                        .map_err(|e| e.to_string())?
                },
                Message::Saved,
            )
        } else {
            Task::none()
        };
        self.library
            .connected(profile.clone(), chrono::Utc::now().timestamp());
        let mut pane = Pane::default();
        pane.commit(profile.folder.as_str().into(), Navigation::Open, entries);
        self.tabs.push(Tab {
            tree: tree::Tree::new(&profile.folder, &pane.entries, self.settings.hidden),
            id: token,
            access,
            pane,
        });
        self.active = self.tabs.len() - 1;
        self.page = Page::Files;
        self.focus = Side::Remote;
        self.notice = None;
        Task::batch([
            remember,
            self.reveal_current(),
            self.project(Side::Remote),
            self.init_local(),
            self.save(false),
        ])
    }
    /// Main dispatch. Asynchronous callbacks carry request identifiers to avoid stale writes.
    pub(super) fn update(&mut self, message: Message) -> Task<Message> {
        // Pointer motion updates the next anchor, not an already open menu.
        if !matches!(
            message,
            Message::Event(_)
                | Message::Tick
                | Message::Saved(_)
                | Message::SystemTheme(_)
                | Message::Projected(..)
                | Message::Children(..)
        ) {
            self.menu = None;
        }
        match message {
            Message::Loaded(result) => {
                self.loading = false;
                match result {
                    Ok((mut library, settings)) => {
                        for job in library.pending.drain(..) {
                            let id = self.token();
                            self.jobs.push(Item::new(id, job, State::Restored));
                        }
                        self.library = library;
                        self.settings = settings;
                    }
                    Err(error) => {
                        self.store = None;
                        return self.warn(format!(
                            "Archivio non disponibile; modifiche solo in memoria. {error}"
                        ));
                    }
                }
            }
            Message::Flushed(Ok(())) => return iced::exit(),
            Message::Saved(Err(e)) | Message::Flushed(Err(e)) => return self.warn(e),
            Message::Saved(Ok(())) | Message::Tick => {}
            Message::SystemTheme(mode) => self.system_theme = mode,
            Message::Dismiss => self.notice = None,
            Message::Form(index) => return self.form(index),
            Message::Drag => return window::latest().and_then(window::drag),
            Message::Zoom => return window::latest().and_then(window::toggle_maximize),
            Message::PinServer if !self.loading && !self.form.busy => {
                let profile = match self.draft() {
                    Ok(p) => p,
                    Err(e) => return self.warn(e),
                };
                self.form.selected = Some(profile.id());
                self.library.toggle_pin(profile);
                return self.save(false);
            }
            Message::PinServer => {}
            Message::ClearHistory => {
                self.library.clear_history();
                return self.save(false);
            }
            Message::CopyPin => {
                if let Some(pin) = self.form.pin.clone() {
                    return iced::clipboard::write(pin);
                }
            }
            Message::Reject => {
                self.form.pin = None;
                self.form.profile.fingerprint = None;
            }
            Message::Edit(field, value) => self.edit(field, value),
            Message::Protocol(p) => {
                if !self.form.busy {
                    self.form.profile.protocol = p;
                    self.form.profile.key = None;
                    self.form.profile.ca = None;
                    self.form.profile.active = false;
                    self.form.insecure = false;
                    self.edit(Field::Port, p.port().to_string());
                }
            }
            Message::Advanced => self.form.advanced = !self.form.advanced,
            Message::Active(on) => self.form.profile.active = on,
            Message::Remember(on) => self.form.remember = on,
            Message::Insecure(on) => self.form.insecure = on,
            Message::PickKey => {
                let id = self.form.token;
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .pick_file()
                            .await
                            .map(|f| f.path().to_owned())
                    },
                    move |path| Message::Key(id, path),
                );
            }
            Message::Key(id, path) => {
                if self.form.token == id && path.is_some() {
                    if self.form.profile.protocol == Protocol::Sftp {
                        self.form.profile.key = path;
                    } else {
                        self.form.profile.ca = path;
                    }
                }
            }
            Message::Password(token, secret) => {
                if self.form.token == token
                    && let Some(password) = secret
                {
                    self.form.secret = password;
                }
            }
            Message::Connect => return self.connect(),
            Message::Trust => {
                self.form.profile.fingerprint = self.form.pin.take();
                return self.connect();
            }
            Message::Connected(token, access, result) => {
                return self.connected(token, access, result);
            }
            Message::Back if matches!(self.page, Page::View { connection: true }) => {
                self.page = Page::Connect;
            }
            Message::Back if self.page == Page::Connect && self.form.pin.is_some() => {
                self.form.pin = None;
            }
            Message::Back => {
                self.folder = None;
                self.removal = None;
                self.tools = tools::Tools::default();
                self.notice = None;
                self.form.busy = false;
                self.form.token = self.token();
                self.page = if self.tabs.is_empty() {
                    Page::Connect
                } else {
                    Page::Files
                };
            }
            Message::Preferences => {
                if !self.form.busy {
                    self.notice = None;
                    self.page = Page::View {
                        connection: self.page == Page::Connect,
                    };
                }
            }
            Message::Set(key) => {
                // The local folder still has to be chosen, so reveal the panel it is in.
                if self.page == Page::Tools(tools::Inspect::Compare) {
                    self.page = Page::Files;
                }
                return self.configure(key);
            }
            Message::Tab(index) => {
                if index < self.tabs.len() {
                    self.active = index;
                    self.page = Page::Files;
                    self.focus = Side::Remote;
                    return self.reveal_current();
                }
            }
            Message::Disconnect => {
                if !self.tabs.is_empty() {
                    self.tabs.remove(self.active);
                    self.active = self.active.saturating_sub(1);
                    if self.tabs.is_empty() {
                        return self.form(None);
                    }
                    return self.reveal_current();
                }
            }
            Message::Bookmark(path) => return self.bookmark(path),
            Message::Branch(path) => return self.toggle_branch(path),
            Message::Children(id, token, path, result) => {
                return self.children(id, token, path, result);
            }
            Message::TreeScroll(offset) => self.tree_offset = offset,
            Message::DirectoryMenu(folder) => {
                if self.page == Page::Files {
                    self.focus = folder.side();
                    self.menu = Some((Menu::Directory(folder), self.pointer));
                }
            }
            Message::CopyPath(path) => return iced::clipboard::write(path),
            Message::NewFolder(folder) => return self.new_folder(folder),
            Message::Created(id, folder, result) => return self.created(id, folder, result),
            Message::Favorite(index) => return self.favorite(index),
            Message::Navigate(side, how, path) => {
                self.page = Page::Files;
                self.focus = side;
                self.tools = tools::Tools::default();
                return self.navigate(side, how, path);
            }
            Message::Listed(token, path, how, result) => {
                return self.listed(token, path, how, result);
            }
            Message::Filter(side, value) => {
                if let Some(pane) = self.pane_mut(side) {
                    pane.query = value;
                    pane.offset = 0.;
                    pane.selected.clear();
                    pane.anchor = None;
                }
                return Task::batch([self.project(side), reset_scroll(side)]);
            }
            Message::Sort(side, key) => {
                if let Some(pane) = self.pane_mut(side) {
                    pane.descending = pane.sort == key && !pane.descending;
                    pane.sort = key;
                }
                return self.project(side);
            }
            Message::Projected(token, rows) => {
                if self.local.revision == token {
                    self.local.rows = rows;
                } else if let Some(tab) = self.tabs.iter_mut().find(|t| t.pane.revision == token) {
                    tab.pane.rows = rows;
                }
            }
            Message::Scroll(side, offset) => {
                if let Some(pane) = self.pane_mut(side) {
                    pane.offset = offset;
                }
            }
            Message::Context(side, index) => {
                if self.page != Page::Files {
                    return Task::none();
                }
                if let Some(pane) = self.pane_mut(side)
                    && index < pane.entries.len()
                {
                    if !pane.selected.contains(&index) {
                        pane.select(index, false, false);
                    }
                    self.focus = side;
                    self.menu = Some((Menu::Selection(side), self.pointer));
                }
            }
            Message::Cancel => {
                if !matches!(self.page, Page::Connect | Page::Files) {
                    return self.update(Message::Back);
                }
            }
            Message::CloseMenu => {}
            Message::Select(side, index) => {
                self.focus = side;
                let modifiers = self.modifiers;
                if let Some(pane) = self.pane_mut(side)
                    && index < pane.entries.len()
                {
                    pane.select(index, modifiers.command(), modifiers.shift());
                }
            }
            Message::Open(side, index) => return self.open(side, index),
            Message::Tools => {
                if self.page == Page::Files && self.active < self.tabs.len() {
                    self.menu = Some((Menu::Actions, self.pointer));
                }
            }
            Message::ShowTool(kind) => {
                if self.page != Page::Files || self.active >= self.tabs.len() {
                    return Task::none();
                }
                self.page = Page::Tools(kind);
                self.tools = tools::Tools::default();
                self.value.clear();
                self.notice = None;
                if kind == tools::Inspect::Search {
                    return operation::focus("recursive-search");
                }
            }
            Message::Inspect(kind) => return self.inspect(kind),
            Message::Report(token, report) => {
                if self.tools.token == token {
                    self.tools.task = None;
                    self.tools.report = Some(report);
                }
            }
            Message::Apply(direction) => return self.apply_plan(direction),
            Message::Clipboard(side) => {
                if let Some(pane) = self.pane(side) {
                    let paths = pane
                        .selected
                        .iter()
                        .filter_map(|index| pane.entries.get(*index))
                        .map(|e| {
                            PathBuf::from(&pane.path)
                                .join(&e.name)
                                .display()
                                .to_string()
                        })
                        .collect::<Vec<_>>();
                    if !paths.is_empty() {
                        self.page = Page::Files;
                        return iced::clipboard::write(paths.join("\n"));
                    }
                }
            }
            Message::Removed(side, id, folder, result) => {
                return self.removed(side, id, folder, result);
            }
            Message::Action(Action::Delete(side)) => return self.request_removal(side),
            Message::Action(action) => {
                self.notice = None;
                if let Some(tab) = self.tabs.get(self.active) {
                    self.value = match action {
                        Action::Path => tab.pane.path.clone(),
                        Action::Rename => {
                            tab.pane.one().map(|e| e.name.clone()).unwrap_or_default()
                        }
                        _ => String::new(),
                    };
                    self.page = Page::Action(action);
                    return operation::focus("action");
                }
            }
            Message::Confirm => return self.confirm(),
            Message::Changed(id, result) => {
                if let Err(e) = result {
                    return self.warn(e);
                }
                if self.tabs.get(self.active).is_some_and(|tab| tab.id == id) {
                    return self.reload(Side::Remote);
                }
            }
            Message::Copy(direction) => {
                self.page = Page::Files;
                return self.copy(direction);
            }
            Message::Upload(tab, path, files) => return self.upload(tab, path, files),
            Message::Download(tab, path, files, local) => {
                if let Some(local) = local {
                    return self.download(tab, path, files, local);
                }
            }
            Message::Job(id, action) => return self.job_action(id, action),
            Message::ClearJobs => self.jobs.retain(Item::pending),
            Message::Finished(id, state) => return self.finished(id, state),
            Message::Event(event) => return self.event(event),
            Message::Close => {
                if self.loading {
                    return iced::exit();
                }
                if self
                    .jobs
                    .iter()
                    .any(|j| matches!(j.state, State::Ready | State::Working))
                {
                    self.page = Page::Closing;
                } else {
                    return self.save(true);
                }
            }
            Message::Exit => return self.save(true),
        }
        Task::none()
    }
}

/// Scroll identity is stable across sorting and split mode.
pub(super) fn list_id(side: Side) -> &'static str {
    match side {
        Side::Remote => "remote-files",
        Side::Local => "local-files",
    }
}
/// Resets both the scrollable widget and its virtualized model on navigation.
fn reset_scroll(side: Side) -> Task<Message> {
    operation::snap_to(
        list_id(side),
        iced::widget::scrollable::RelativeOffset::START,
    )
}

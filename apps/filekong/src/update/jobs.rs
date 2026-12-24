//! File pickers and job scheduling; no file bytes cross the UI boundary.
use super::*;

impl App {
    /// Captures the original folder and selection before showing a native dialog.
    pub(super) fn copy(&mut self, direction: Direction) -> Task<Message> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Task::none();
        };
        let id = tab.id;
        let Ok(path) = RemotePath::try_from(tab.pane.path.clone()) else {
            return self.warn("Percorso non valido");
        };
        let local = self.settings.panel == Panel::Split && !self.local.path.is_empty();
        match direction {
            Direction::Upload => {
                if local && !self.local.selected.is_empty() {
                    let files = self
                        .local
                        .selected
                        .iter()
                        .filter_map(|i| self.local.entries.get(*i))
                        .map(|e| PathBuf::from(&self.local.path).join(&e.name))
                        .collect();
                    return self.upload(id, path, files);
                }
                Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Carica file")
                            .pick_files()
                            .await
                            .unwrap_or_default()
                            .into_iter()
                            .map(|file| file.path().to_owned())
                            .collect()
                    },
                    move |files| Message::Upload(id, path.clone(), files),
                )
            }
            Direction::Download => {
                let entries: Vec<_> = tab
                    .pane
                    .selected
                    .iter()
                    .filter_map(|i| tab.pane.entries.get(*i))
                    .cloned()
                    .collect();
                if entries.is_empty() {
                    return self.warn("Seleziona almeno un elemento da scaricare");
                }
                if local {
                    return self.download(id, path, entries, PathBuf::from(&self.local.path));
                }
                Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Scarica in…")
                            .pick_folder()
                            .await
                            .map(|folder| folder.path().to_owned())
                    },
                    move |dir| Message::Download(id, path.clone(), entries.clone(), dir),
                )
            }
        }
    }
    /// Converts local paths into safe destination names without following links.
    pub(super) fn upload(
        &mut self,
        id: u64,
        path: RemotePath,
        files: Vec<PathBuf>,
    ) -> Task<Message> {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
            return Task::none();
        };
        let profile = tab.access.profile.id();
        let mut jobs = vec![];
        for local in files {
            let Some(name) = local.file_name().and_then(|s| s.to_str()) else {
                return self.warn("Nome locale non valido");
            };
            let Ok(remote) = path.child(name) else {
                return self.warn("Nome non sicuro");
            };
            let Ok(meta) = local.symlink_metadata() else {
                return self.warn("File locale non disponibile");
            };
            if !meta.is_dir() && !meta.is_file() {
                return self.warn("Seleziona solo file e cartelle regolari");
            }
            jobs.push(Job {
                profile: profile.clone(),
                direction: Direction::Upload,
                local,
                remote,
                directory: meta.is_dir(),
                size: meta.is_file().then_some(meta.len()),
            });
        }
        self.enqueue(jobs)
    }
    /// Every remote name must pass component validation before joining it locally.
    pub(super) fn download(
        &mut self,
        id: u64,
        path: RemotePath,
        files: Vec<Entry>,
        local: PathBuf,
    ) -> Task<Message> {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
            return Task::none();
        };
        let profile = tab.access.profile.id();
        let mut jobs = vec![];
        for file in files {
            let Ok(remote) = path.child(&file.name) else {
                return self.warn("Nome non sicuro");
            };
            if file.link {
                return self.warn("I collegamenti non vengono scaricati automaticamente");
            }
            jobs.push(Job {
                profile: profile.clone(),
                direction: Direction::Download,
                local: local.join(file.name),
                remote,
                directory: file.directory,
                size: file.size,
            });
        }
        self.enqueue(jobs)
    }
    /// Adds a whole selection before dispatching to preserve user ordering.
    pub(super) fn enqueue(&mut self, jobs: Vec<Job>) -> Task<Message> {
        if jobs.is_empty() {
            return Task::none();
        }
        for job in jobs {
            let id = self.token();
            self.jobs.push(Item::new(id, job, State::Ready));
        }
        Task::batch([self.save(false), self.schedule()])
    }
    /// Starts independent sessions so data streams cannot block directory controls.
    pub(super) fn schedule(&mut self) -> Task<Message> {
        let mut tasks = vec![];
        while let Some(i) = queue::next(&self.jobs, self.settings.parallel) {
            let item = &mut self.jobs[i];
            let Some(access) = self
                .tabs
                .iter()
                .find(|t| t.access.profile.id() == item.job.profile)
                .map(|t| t.access.clone())
            else {
                item.state = State::Failed("Ricollega il server e riprova".into());
                continue;
            };
            let id = item.id;
            let job = item.job.clone();
            let (progress, rx) = watch::channel(Progress::default());
            item.progress = rx;
            item.state = State::Working;
            item.control.send_replace(Control::Running);
            let transfer = Transfer {
                control: item.control.subscribe(),
                progress,
                limit: u64::from(self.settings.bandwidth) * 1024,
                replace_local: std::mem::take(&mut item.replace),
            };
            tasks.push(Task::perform(
                async move {
                    let mut session = Session::connect(&access.profile, &access.secret).await?;
                    transfer.run(&mut session, job).await
                },
                move |result: Result<(), Error>| {
                    Message::Finished(
                        id,
                        match result {
                            Ok(()) => State::Done,
                            Err(Error::Conflict(_)) => State::Conflict,
                            Err(Error::Cancelled) => State::Cancelled,
                            Err(e) => State::Failed(e.to_string()),
                        },
                    )
                },
            ));
        }
        Task::batch(tasks)
    }
    /// A completed transfer refreshes only the endpoint that actually changed.
    pub(super) fn finished(&mut self, id: u64, state: State) -> Task<Message> {
        let Some(item) = self.jobs.iter_mut().find(|j| j.id == id) else {
            return Task::none();
        };
        item.state = state;
        let refresh = if item.state == State::Done {
            match item.job.direction {
                Direction::Upload
                    if self
                        .tabs
                        .get(self.active)
                        .is_some_and(|t| t.access.profile.id() == item.job.profile) =>
                {
                    self.reload(Side::Remote)
                }
                Direction::Download if !self.local.path.is_empty() => self.reload(Side::Local),
                _ => Task::none(),
            }
        } else {
            self.settings.queue = true;
            Task::none()
        };
        Task::batch([refresh, self.schedule(), self.save(false)])
    }
    /// Applies a decision to one item only; replace permissions never survive restarts.
    pub(super) fn job_action(&mut self, id: u64, action: JobAction) -> Task<Message> {
        let Some(index) = self.jobs.iter().position(|j| j.id == id) else {
            return Task::none();
        };
        let item = &mut self.jobs[index];
        if item.state == State::Working {
            if let JobAction::Signal(signal) = action {
                item.control.send_replace(signal);
            }
            return Task::none();
        }
        match action {
            JobAction::Dismiss | JobAction::Signal(Control::Cancel) => {
                self.jobs.remove(index);
            }
            JobAction::Signal(_) => {}
            JobAction::Reveal => {
                let path = item.job.local.clone();
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || reveal(&path))
                            .await
                            .map_err(|e| e.to_string())?
                    },
                    Message::Saved,
                );
            }
            JobAction::First => {
                let item = self.jobs.remove(index);
                self.jobs.insert(0, item);
            }
            JobAction::Retry => item.state = State::Ready,
            JobAction::Replace
                if item.job.direction == Direction::Download && !item.job.directory =>
            {
                item.replace = true;
                item.state = State::Ready;
            }
            JobAction::Replace => {}
            JobAction::KeepBoth => {
                let name = format!("copia-{}-{}", id, item.job.remote.name());
                if item.job.direction == Direction::Download {
                    item.job.local.set_file_name(name);
                } else if let Ok(remote) = item.job.remote.parent().child(&name) {
                    item.job.remote = remote;
                }
                item.state = State::Ready;
            }
        }
        Task::batch([self.save(false), self.schedule()])
    }
}

/// Shows a finished download without opening it. The path is passed as one argument.
fn reveal(path: &std::path::Path) -> Result<(), String> {
    let mut command = if cfg!(target_os = "macos") {
        let mut open = std::process::Command::new("/usr/bin/open");
        open.arg("-R").arg(path);
        open
    } else {
        let mut open = std::process::Command::new("xdg-open");
        open.arg(path.parent().unwrap_or(path));
        open
    };
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        _ => Err("Elemento non trovato: forse è stato spostato o eliminato".into()),
    }
}

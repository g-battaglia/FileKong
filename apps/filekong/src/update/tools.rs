//! Explicit, cancellable inspection and non-destructive folder comparison.
use super::*;
use filekong_core::{Comparison, compare};
use iced::widget::image::Handle;

/// Read-only requests share one cancellable task per window.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inspect {
    /// Decode a small image or text document locally.
    Preview,
    /// Search by name below the open remote folder.
    Search,
    /// Plan missing files in both directions.
    Compare,
}
/// Inspection results contain data, never automatically executed commands.
#[derive(Clone)]
pub(crate) enum Report {
    /// UTF-8 preview.
    Text(String),
    /// Diagnostic, kept apart from the contents of a file.
    Failed(String),
    /// Decoded raster with an enforced pixel budget.
    Image(Handle),
    /// Matching full paths.
    Found(Vec<RemotePath>),
    /// Reviewed copies and collisions which cannot safely be resolved automatically.
    Plan(Vec<Job>, Vec<String>),
}
/// Transient state is discarded on Back; dropping the handle aborts network work.
#[derive(Default)]
pub(crate) struct Tools {
    /// Monotonic request generation.
    pub token: u64,
    /// Current worker.
    pub task: Option<iced::task::Handle>,
    /// Last completed inspection.
    pub report: Option<Arc<Report>>,
}

impl App {
    /// Pins all inspection inputs to the same session and directories.
    pub(super) fn inspect(&mut self, kind: Inspect) -> Task<Message> {
        let token = self.token();
        let Some(tab) = self.tabs.get(self.active) else {
            return Task::none();
        };
        let Ok(path) = RemotePath::try_from(tab.pane.path.clone()) else {
            return self.warn("Percorso non valido");
        };
        let selected = tab.pane.one().cloned();
        let local = PathBuf::from(&self.local.path);
        let access = tab.access.clone();
        let query = self.value.to_lowercase();
        if matches!(kind, Inspect::Search) && query.trim().is_empty() {
            return self.warn("Inserisci una parte del nome da cercare");
        }
        if kind == Inspect::Compare
            && (self.settings.panel != Panel::Split
                || self.local.path.is_empty()
                || self.local.busy
                || tab.pane.busy)
        {
            return self.warn("Apri entrambe le cartelle prima del confronto");
        }
        self.notice = None;
        self.page = Page::Tools(kind);
        let (task, handle) = Task::perform(
            async move {
                let result = async {
                    let mut session = Session::connect(&access.profile, &access.secret).await?;
                    match kind {
                        Inspect::Preview => {
                            let item = selected
                                .filter(|e| !e.directory && !e.link)
                                .ok_or(Error::Invalid("Seleziona un file regolare"))?;
                            let limit = 12 * 1024 * 1024;
                            if item.size.is_some_and(|n| n > u64::from(limit)) {
                                return Err(Error::Invalid("Anteprima disponibile fino a 12 MiB"));
                            }
                            let bytes = session.preview(&path.child(&item.name)?, limit).await?;
                            tokio::task::spawn_blocking(move || decode(bytes))
                                .await
                                .map_err(|_| Error::Invalid("Anteprima non disponibile"))?
                        }
                        Inspect::Search => search(&mut session, path, &query).await,
                        Inspect::Compare => {
                            compare_tree(&mut session, path, local, &access.profile.id()).await
                        }
                    }
                }
                .await;
                result.unwrap_or_else(|e| Report::Failed(e.to_string()))
            },
            move |report| Message::Report(token, Arc::new(report)),
        )
        .abortable();
        self.tools = Tools {
            token,
            task: Some(handle.abort_on_drop()),
            report: None,
        };
        task
    }
    /// Copies only missing names after the preview. No delete or overwrite flags.
    pub(super) fn apply_plan(&mut self, direction: Option<Direction>) -> Task<Message> {
        let Some(Report::Plan(jobs, _)) = self.tools.report.as_deref() else {
            return Task::none();
        };
        let selected = jobs
            .iter()
            .filter(|j| direction.is_none_or(|d| d == j.direction))
            .cloned()
            .collect();
        self.page = Page::Files;
        self.tools = Tools::default();
        self.enqueue(selected)
    }
}

/// Rejects active formats and oversized raster headers before allocating pixels.
fn decode(bytes: Vec<u8>) -> Result<Report, Error> {
    if matches!(
        image::guess_format(&bytes),
        Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        let invalid = || Error::Invalid("Immagine non valida o troppo grande");
        let (w, h) = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()?
            .into_dimensions()
            .map_err(|_| invalid())?;
        if u64::from(w) * u64::from(h) > 24_000_000 {
            return Err(invalid());
        }
        let img = image::load_from_memory(&bytes)
            .map_err(|_| invalid())?
            .thumbnail(1200, 900)
            .into_rgba8();
        Ok(Report::Image(Handle::from_rgba(
            img.width(),
            img.height(),
            img.into_raw(),
        )))
    } else {
        let text = String::from_utf8(bytes)
            .map_err(|_| Error::Invalid("Anteprima solo per testo UTF-8, PNG e JPEG"))?;
        if text.contains('\0') {
            return Err(Error::Invalid("File binario non visualizzabile"));
        }
        Ok(Report::Text(text.chars().take(16_384).collect()))
    }
}

/// Stops at a documented result cap and never descends into symlinks.
async fn search(session: &mut Session, root: RemotePath, query: &str) -> Result<Report, Error> {
    let mut pending = vec![root];
    let mut found = vec![];
    while let Some(folder) = pending.pop() {
        for entry in session.list(&folder).await? {
            if entry.link {
                continue;
            }
            let path = folder.child(&entry.name)?;
            if entry.name.to_lowercase().contains(query) {
                found.push(path.clone());
                if found.len() == 200 {
                    return Ok(Report::Found(found));
                }
            }
            if entry.directory {
                pending.push(path);
            }
        }
    }
    Ok(Report::Found(found))
}

/// Builds a preview from fresh listings, never from the currently filtered table.
async fn compare_tree(
    session: &mut Session,
    root: RemotePath,
    local: PathBuf,
    profile: &str,
) -> Result<Report, Error> {
    if !local.is_absolute() {
        return Err(Error::Invalid("Scegli una cartella locale"));
    }
    let mut pending = vec![(root, local)];
    let mut jobs = vec![];
    let mut conflicts = vec![];
    while let Some((remote, local)) = pending.pop() {
        let (left, right) = tokio::try_join!(local_list(&local), session.list(&remote))?;
        for difference in compare(&left, &right)? {
            match difference {
                Comparison::Directory(name) => {
                    pending.push((remote.child(&name)?, local.join(name)))
                }
                Comparison::Review(name) => {
                    conflicts.push(remote.child(&name)?.as_str().to_owned())
                }
                Comparison::Missing(direction, item) => jobs.push(Job {
                    direction,
                    profile: profile.to_owned(),
                    local: local.join(&item.name),
                    remote: remote.child(&item.name)?,
                    directory: item.directory,
                    size: item.size,
                }),
            }
            if jobs.len() + conflicts.len() > 1000 {
                return Err(Error::Invalid(
                    "Oltre 1.000 differenze. Confronta una sottocartella.",
                ));
            }
        }
    }
    Ok(Report::Plan(jobs, conflicts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::folders::tests::browser;

    #[test]
    /// Previewing binary or very long text cannot create an unbounded text widget.
    fn preview_limits() {
        assert!(decode(vec![0, 1]).is_err());
        assert!(matches!(decode(vec![b'x';40_000]),Ok(Report::Text(s)) if s.len()==16_384));
    }
    /// Escape from a focused field closes a sheet, but never leaves the browser or a draft.
    #[test]
    fn escape_closes_only_sheets() {
        let mut app = browser(Profile::default());
        let _ = app.update(Message::ShowTool(Inspect::Search));
        assert!(app.page == Page::Tools(Inspect::Search) && app.tools.task.is_none());
        let _ = app.update(Message::Cancel);
        assert!(app.page == Page::Files);
        let _ = app.update(Message::Cancel);
        assert!(app.page == Page::Files);
        let _ = app.update(Message::Form(None));
        let _ = app.update(Message::Cancel);
        assert!(app.page == Page::Connect);
    }
    /// Preferences return to the window they cover, with its unsaved address intact.
    #[test]
    fn preferences_keep_connection_draft() {
        let mut app = browser(Profile::default());
        let _ = app.update(Message::Form(None));
        let _ = app.update(Message::Edit(Field::Address, "draft.example.org".into()));
        let _ = app.update(Message::Preferences);
        assert!(app.page == Page::View { connection: true });
        let _ = app.update(Message::Back);
        assert!(app.page == Page::Connect && app.form.address == "draft.example.org");
    }
    /// Without a local folder there is nothing to compare: explain, never start reading.
    #[test]
    fn comparison_requires_both_folders() {
        let mut app = browser(Profile::default());
        let _ = app.update(Message::ShowTool(Inspect::Compare));
        let _ = app.update(Message::Inspect(Inspect::Compare));
        assert!(app.tools.task.is_none() && app.notice.is_some());
        let _ = app.update(Message::Set(OptionKey::Panel(Panel::Split)));
        assert!(app.page == Page::Files && app.settings.panel == Panel::Split);
    }
}

//! The one-pane and split browsers share the same virtualized rows.
use super::*;
use iced::widget::{column, text::Wrapping};
use update::folders::Folder;

/// Compact file size, distinguishing unknown length from an empty file.
fn bytes(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if value < 1000.0 {
            return if unit == "B" {
                format!("{n} B")
            } else {
                format!("{value:.1} {unit}").replace('.', ",")
            };
        }
        value /= 1000.;
    }
    format!("{value:.1} PB")
}

/// Provides a dedicated folder-up action without populating the list with `..`.
fn parent(pane: &Pane, side: Side) -> String {
    if side == Side::Local {
        Path::new(&pane.path)
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| pane.path.clone())
    } else {
        RemotePath::try_from(pane.path.clone())
            .unwrap_or_default()
            .parent()
            .as_str()
            .into()
    }
}
/// The toolbar prioritizes transfer direction and hides advanced controls at small sizes.
pub(super) fn browser(app: &App) -> Ui<'_> {
    let Some(tab) = app.tabs.get(app.active) else {
        return connections::page(app);
    };
    let p = &tab.access.profile;
    let split = app.settings.panel == Panel::Split;
    let sidebar_open = app.settings.sidebar && (!split || app.size.width >= 920.);
    let mut toolbar = row![].align_y(Center).spacing(3);
    if !sidebar_open {
        if cfg!(target_os = "macos") {
            toolbar = toolbar.push(space().width(72));
        }
        toolbar = toolbar.push(outline::toggle());
    }
    let current = RemotePath::try_from(tab.pane.path.clone()).unwrap_or_default();
    let name = if current.name().is_empty() || !sidebar_open {
        p.host.as_str()
    } else {
        current.name()
    };
    let folder = svg(svg::Handle::from_memory(
        &include_bytes!("../../assets/folder.svg")[..],
    ))
    .width(21)
    .height(19);
    toolbar = toolbar.push(drag_area(
        row![
            folder,
            container(title(name, 15).wrapping(Wrapping::None))
                .clip(true)
                .width(Fill)
        ]
        .align_y(Center)
        .spacing(8),
    ));
    if !sidebar_open {
        if app.size.width >= 850. || p.protocol.insecure() {
            toolbar = toolbar.push(text(p.protocol.to_string()).size(12).style(muted));
        }
        toolbar = toolbar.push(icon_button(
            "M12 5v14M5 12h14",
            "Nuova connessione",
            Some(Message::Form(None)),
        ));
    }
    let creation_target = if split && app.focus == Side::Local {
        Folder::from_pane(Side::Local, &app.local)
    } else {
        Some(Folder::Remote(current.clone()))
    };
    if let Some(target) = creation_target.filter(|folder| folder.supports_creation(p)) {
        toolbar = toolbar.push(icon_button(
            "M2 6q0-2 2-2h5l3 3h8q2 0 2 2v9q0 2-2 2H4q-2 0-2-2ZM12 10v7M8.5 13.5h7",
            "Nuova cartella",
            Some(Message::NewFolder(target)),
        ));
    }
    let pinned = app
        .library
        .bookmarks
        .iter()
        .any(|b| b.server == p.id() && b.path == current);
    toolbar = toolbar
        .push(icon_button(
            if pinned {
                "M5 3h14v18l-7-5-7 5ZM9 9l2 2 4-4"
            } else {
                "M5 3h14v18l-7-5-7 5Z"
            },
            if pinned {
                "Rimuovi dai preferiti"
            } else {
                "Aggiungi ai preferiti"
            },
            Some(Message::Bookmark(current)),
        ))
        .push(icon_button(
            "M3 4h18v16H3ZM12 4v16M6 8h3M15 8h3M6 12h3M15 12h3",
            if split { "Solo server" } else { "Affianca" },
            Some(Message::Set(OptionKey::Panel(if split {
                Panel::Single
            } else {
                Panel::Split
            }))),
        ))
        .push(icon_button(SLIDERS, "Vista", Some(Message::Preferences)))
        .push(icon_button(
            "M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M7 12h.4M12 12h.4M17 12h.4",
            "Azioni",
            Some(Message::Tools),
        ));
    // Both transfer directions keep their place, whatever is selected.
    let download = (!tab.pane.selected.is_empty()).then_some(Message::Copy(Direction::Download));
    toolbar = toolbar.push(
        row![
            command("Scarica", download, false),
            primary("Carica", Message::Copy(Direction::Upload))
        ]
        .padding(iced::Padding::ZERO.left(7))
        .spacing(6),
    );
    let mut frame = column![container(toolbar).padding([3, 12]), rule::horizontal(1)];
    if app.tabs.len() > 1 {
        let mut tabs = row![].spacing(5);
        for (i, tab) in app.tabs.iter().enumerate() {
            let active = i == app.active;
            tabs = tabs.push(
                button(text(tab.access.profile.host.as_str()).size(12.5))
                    .padding([4, 14])
                    .on_press(Message::Tab(i))
                    .style(move |theme, status| {
                        let mut style = quiet(theme, status);
                        if active {
                            style.background =
                                Some(tone(theme, color!(0xe5e5e9), color!(0x48484c)).into());
                        }
                        style.border = border::rounded(7);
                        style
                    }),
            );
        }
        let bar = scrollable::Scrollbar::new().width(4).scroller_width(3);
        frame = frame
            .push(
                scrollable(container(tabs).padding([5, 10]))
                    .direction(scrollable::Direction::Horizontal(bar)),
            )
            .push(rule::horizontal(1));
    }
    let mut body = row![];
    let available = app.size.width - if sidebar_open { SIDEBAR as f32 } else { 0. };
    let ratio = if split {
        app.settings.split.clamp(32, 68)
    } else {
        0
    };
    if split {
        body = body
            .push(
                container(table(app, Side::Local, available * f32::from(ratio) / 100.))
                    .width(FillPortion(ratio)),
            )
            .push(rule::vertical(1));
    }
    let info = app.settings.panel == Panel::Info && available >= 510.;
    body = body.push(
        container(table(
            app,
            Side::Remote,
            available * f32::from(100 - ratio) / 100. - if info { 246. } else { 0. },
        ))
        .width(FillPortion(100 - ratio)),
    );
    if info {
        body = body.push(rule::vertical(1)).push(inspector(&tab.pane));
    }
    frame = frame.push(body.height(Fill)).width(Fill);
    if sidebar_open {
        row![outline::sidebar(app, tab), frame].height(Fill).into()
    } else {
        frame
            .push(rule::horizontal(1))
            .push(
                container(
                    row![
                        text(p.host.as_str()).size(12).style(muted),
                        space().width(Fill),
                        tool("Disconnetti", Message::Disconnect)
                    ]
                    .align_y(Center),
                )
                .padding([2, 10]),
            )
            .into()
    }
}
/// A single fixed-height column header; arrows express sort direction without color.
fn heading(p: &Pane, side: Side, sort: Sort, label: &str) -> Ui<'static> {
    let arrow = if p.sort != sort {
        ""
    } else if p.descending {
        " ↓"
    } else {
        " ↑"
    };
    button(text(format!("{label}{arrow}")).size(12).style(muted))
        .style(quiet)
        .padding([6, 0])
        .on_press(Message::Sort(side, sort))
        .into()
}
/// Keep the trailing folders accessible even when the path is deeper than the pane.
fn crumbs(pane: &Pane, side: Side, width: f32) -> Ui<'_> {
    let mut parts = Vec::new();
    let max = if width > 650. {
        3
    } else if width > 420. {
        2
    } else {
        1
    };
    let mut path = Path::new(&pane.path);
    for _ in 0..max {
        let label = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(if side == Side::Remote { "/" } else { "Locale" });
        let message = if parts.is_empty() && side == Side::Remote {
            Message::Action(Action::Path)
        } else {
            Message::Navigate(side, Navigation::Open, path.display().to_string())
        };
        parts.push((label, message));
        let Some(parent) = path.parent() else {
            break;
        };
        path = parent;
    }
    let mut row = row![].align_y(Center);
    for (i, (name, action)) in parts.into_iter().rev().enumerate() {
        if i > 0 {
            row = row.push(text("›").style(muted).size(14));
        }
        row = row.push(
            container(
                button(text(name).size(13).wrapping(Wrapping::None))
                    .padding([5, 6])
                    .clip(true)
                    .style(quiet)
                    .on_press(action),
            )
            .max_width((width / 5.).max(85.)),
        );
    }
    container(row).width(Fill).clip(true).into()
}
/// Creates only the visible row widgets, using spacers to maintain the scroll range.
fn table(app: &App, side: Side, width: f32) -> Ui<'_> {
    let Some(p) = app.pane(side) else {
        return space().into();
    };
    let local = side == Side::Local;
    let go = |how, path: String| Message::Navigate(side, how, path);
    let up = parent(p, side);
    let path = row![
        icon_button(
            "M15 5l-7 7 7 7",
            "Indietro",
            (!p.past.is_empty()).then(|| go(Navigation::Back, String::new()))
        ),
        icon_button(
            "M9 5l7 7-7 7",
            "Avanti",
            (!p.future.is_empty()).then(|| go(Navigation::Forward, String::new()))
        ),
        icon_button(
            "M12 20V5M6 11l6-6 6 6",
            "Cartella superiore",
            (up != p.path).then(|| go(Navigation::Open, up))
        ),
        crumbs(p, side, width),
        icon_button(
            "M20 11a8 8 0 1 0-2 7M20 4v7h-7",
            "Aggiorna",
            (!p.busy).then(|| go(Navigation::Reload, String::new()))
        )
    ]
    .align_y(Center);
    let placeholder = match (app.settings.panel, side) {
        (Panel::Split, Side::Local) => "Cerca sul computer",
        (Panel::Split, Side::Remote) => "Cerca sul server",
        _ => "Cerca qui",
    };
    let filter = text_input(placeholder, &p.query)
        .style(input_style)
        .id(if local { "local-search" } else { "search" })
        .size(14)
        .padding(7)
        .on_input(move |s| Message::Filter(side, s));
    let mut top = column![].spacing(4);
    if width > 530. {
        top = top.push(path.push(filter.width(170)));
    } else {
        top = top.push(path).push(filter);
    }
    let show_dates = app.settings.dates && width > 486.;
    let show_size = app.settings.sizes && width > 258.;
    let mut headings =
        row![container(heading(p, side, Sort::Name, "Nome")).width(Fill)].spacing(14);
    if show_size {
        headings =
            headings.push(container(heading(p, side, Sort::Size, "Dimensione")).align_right(94));
    }
    if show_dates {
        headings =
            headings.push(container(heading(p, side, Sort::Modified, "Modifica")).width(125));
    }
    let height = if app.settings.compact { 26. } else { 32. };
    let range = p.visible(app.size.height, height);
    let mut rows = column![space().height(range.start as f32 * height)];
    for &index in &p.rows[range.clone()] {
        let item = &p.entries[index];
        let selected = p.selected.contains(&index);
        let icon: &'static [u8] = if item.directory {
            include_bytes!("../../assets/folder.svg")
        } else {
            include_bytes!("../../assets/file.svg")
        };
        let name = container(text(&item.name).size(14).wrapping(Wrapping::None))
            .width(Fill)
            .clip(true);
        let mut line = row![
            svg(svg::Handle::from_memory(icon)).width(21).height(19),
            name
        ]
        .spacing(10)
        .align_y(Center);
        if show_size {
            line = line.push(
                text(
                    item.size
                        .filter(|_| !item.directory)
                        .map(bytes)
                        .unwrap_or_else(|| "—".into()),
                )
                .width(94)
                .align_x(Right)
                .size(13)
                .style(muted),
            );
        }
        if show_dates {
            line = line.push(
                text(item.modified.map(modified).unwrap_or_default())
                    .width(125)
                    .size(13)
                    .style(muted),
            );
        }
        let line = container(line)
            .width(Fill)
            .padding([0, 10])
            .center_y(height)
            .style(move |theme: &Theme| {
                if selected {
                    container::Style {
                        border: border::rounded(6),
                        ..container::background(if theme.extended_palette().is_dark {
                            color!(0x254c78)
                        } else {
                            color!(0xdbeaff)
                        })
                    }
                } else {
                    container::Style::default()
                }
            });
        // Control-click is a secondary click on macOS, not a keyboard selection.
        let press = if cfg!(target_os = "macos") && app.modifiers.control() {
            Message::Context(side, index)
        } else {
            Message::Select(side, index)
        };
        rows = rows.push(
            mouse_area(line)
                .on_press(press)
                .on_double_click(Message::Open(side, index))
                .on_right_press(Message::Context(side, index)),
        );
    }
    rows = rows.push(space().height((p.rows.len() - range.end) as f32 * height));
    if p.rows.is_empty() {
        rows = rows.push(
            container(
                text(if p.busy {
                    "Lettura in corso…"
                } else if p.query.is_empty() {
                    "Cartella vuota"
                } else {
                    "Nessun risultato"
                })
                .style(muted),
            )
            .center_x(Fill)
            .padding(32),
        );
    }
    // The scrollbar gets the gutter beside the rows instead of covering the last column.
    let rows = container(rows.width(Fill)).padding(iced::Padding::ZERO.right(6));
    let list = scroller(rows)
        .id(update::list_id(side))
        .height(Fill)
        .on_scroll(move |v| Message::Scroll(side, v.absolute_offset().y));
    let status = match (p.busy, p.rows.len(), p.selected.len()) {
        (true, _, _) => "Aggiornamento…".into(),
        (_, 1, 0) => "1 elemento".into(),
        (_, n, 0) => format!("{n} elementi"),
        (_, n, 1) => format!("1 di {n} selezionato"),
        (_, n, k) => format!("{k} di {n} selezionati"),
    };
    let content = column![
        container(top).padding([7, 10]),
        container(headings).padding([0, 17]),
        container(rule::horizontal(1)).padding([0, 10]),
        container(list)
            .padding(iced::Padding::from([3, 1]).left(7))
            .height(Fill),
        rule::horizontal(1),
        container(text(status).size(12).style(muted))
            .center_x(Fill)
            .padding([6, 12])
    ]
    .height(Fill);
    // Row mouse areas capture their own presses first. The outer hit target also
    // covers an entirely empty directory and the gutter below the last row.
    let Some(folder) = Folder::from_pane(side, p) else {
        return content.into();
    };
    let menu = Message::DirectoryMenu(folder);
    let mut background = mouse_area(content).on_right_press(menu.clone());
    if cfg!(target_os = "macos") && app.modifiers.control() {
        background = background.on_press(menu);
    }
    background.into()
}
/// Label and value share a baseline and wrap independently of each other.
fn detail<'a>(label: &'static str, value: String) -> Ui<'a> {
    row![
        text(label).size(12.5).style(muted).width(78),
        text(value).size(12.5).width(Fill)
    ]
    .into()
}
/// Local time in the compact form used by the list and the details panel.
fn modified(time: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(time)
        .format("%d/%m/%y  %H:%M")
        .to_string()
}
/// Keeps file metadata in the window instead of opening another one.
fn inspector(pane: &Pane) -> Ui<'_> {
    let close = Message::Set(OptionKey::Panel(Panel::Single));
    let mut details = column![
        row![
            title("Dettagli", 12).style(muted),
            space().width(Fill),
            icon_button(CROSS, "Chiudi dettagli", Some(close))
        ]
        .align_y(Center)
    ]
    .spacing(14);
    if let Some(item) = pane.one() {
        let kind = match (item.link, item.directory) {
            (true, _) => "Collegamento",
            (_, true) => "Cartella",
            _ => "File",
        };
        let mut facts = column![detail("Tipo", kind.into())].spacing(6);
        if let Some(size) = item.size.filter(|_| !item.directory) {
            facts = facts.push(detail("Dimensione", bytes(size)));
        }
        if let Some(time) = item.modified {
            facts = facts.push(detail("Modifica", modified(time)));
        }
        if let Some(mode) = item.mode {
            facts = facts.push(detail("Permessi", format!("{mode:o}")));
        }
        let mut actions = row![].spacing(6);
        if !item.directory && !item.link {
            actions = actions.push(secondary(
                "Anteprima",
                Message::Inspect(update::tools::Inspect::Preview),
            ));
        }
        details = details
            .push(title(&item.name, 15))
            .push(facts)
            .push(actions.push(secondary("Scarica", Message::Copy(Direction::Download))));
    } else {
        details = details.push(
            text("Seleziona un file per vedere i dettagli.")
                .size(13)
                .style(muted),
        );
    }
    container(details)
        .padding([8, 16])
        .width(245)
        .height(Fill)
        .style(rail)
        .into()
}
/// What a job is doing now, with the total whenever the server reported one.
fn status(item: &Item) -> String {
    let sample = *item.progress.borrow();
    match &item.state {
        State::Ready => "In coda".into(),
        State::Working if *item.control.borrow() == Control::Paused => "In pausa".into(),
        State::Working => {
            let speed = bytes(sample.speed);
            match item.job.size.filter(|total| *total > 0) {
                Some(total) => format!("{} di {} · {speed}/s", bytes(sample.bytes), bytes(total)),
                None => format!("{} · {speed}/s", bytes(sample.bytes)),
            }
        }
        State::Failed(error) => error.clone(),
        State::Conflict => "Esiste già".into(),
        State::Cancelled => "Annullato".into(),
        State::Done => "Completato".into(),
        State::Restored => "Interrotto".into(),
    }
}
/// File name first, destination and progress below; only relevant commands on the right.
fn transfer(item: &Item) -> Ui<'_> {
    let job = &item.job;
    let (arrow, name, target) = if job.direction == Direction::Upload {
        let name = job.local.file_name().unwrap_or(job.local.as_os_str());
        (
            "M12 19V5M6 11l6-6 6 6",
            name.to_string_lossy().into_owned(),
            job.remote.parent().as_str().to_owned(),
        )
    } else {
        let folder = job.local.parent().unwrap_or(&job.local);
        (
            "M12 5v14M6 13l6 6 6-6",
            job.remote.name().to_owned(),
            folder.display().to_string(),
        )
    };
    let label = column![
        text(name).size(13).wrapping(Wrapping::None),
        text(format!("{} · in {target}", status(item)))
            .size(11.5)
            .style(muted)
            .wrapping(Wrapping::None)
    ]
    .spacing(2);
    let mut line = row![
        icon(arrow, 15, |theme| theme.palette().primary),
        container(label).width(Fill).clip(true)
    ]
    .align_y(Center)
    .spacing(9);
    let act = |action| Message::Job(item.id, action);
    let symbol = |path, label, action| icon_button(path, label, Some(act(action)));
    let word = |label: &str, action| tool(label, act(action));
    match item.state {
        State::Working => {
            if let Some(total) = job.size.filter(|total| *total > 0) {
                let done = item.progress.borrow().bytes as f32 / total as f32;
                let bar = progress_bar(0.0..=1.0, done).girth(5).style(|theme| {
                    let mut style = progress_bar::primary(theme);
                    style.background = tone(theme, color!(0xd9d9de), color!(0x4a4a4e)).into();
                    style.border = border::rounded(3);
                    style
                });
                line = line.push(container(bar).width(140));
            }
            let (path, label, signal) = if *item.control.borrow() == Control::Paused {
                ("M8 5v14l11-7Z", "Riprendi", Control::Running)
            } else {
                ("M9 5v14M15 5v14", "Pausa", Control::Paused)
            };
            line = line
                .push(symbol(path, label, JobAction::Signal(signal)))
                .push(symbol(CROSS, "Annulla", JobAction::Signal(Control::Cancel)));
        }
        State::Conflict => {
            if job.direction == Direction::Download && !job.directory {
                line = line.push(word("Sostituisci", JobAction::Replace));
            }
            line = line
                .push(word("Conserva entrambi", JobAction::KeepBoth))
                .push(word("Salta", JobAction::Dismiss));
        }
        State::Ready => {
            line = line.push(word("Priorità", JobAction::First)).push(symbol(
                CROSS,
                "Annulla",
                JobAction::Dismiss,
            ));
        }
        State::Failed(_) | State::Restored => {
            line = line.push(word("Ricomincia", JobAction::Retry)).push(symbol(
                CROSS,
                "Rimuovi",
                JobAction::Dismiss,
            ));
        }
        State::Done | State::Cancelled => {
            line = line.push(symbol(CROSS, "Rimuovi", JobAction::Dismiss));
        }
    }
    line.height(40).into()
}
/// Shows just the current job unless the user expands the queue.
pub(super) fn queue(app: &App) -> Ui<'_> {
    let active = app.jobs.iter().filter(|j| j.pending()).count();
    let expanded = app.settings.queue;
    let current = app
        .jobs
        .iter()
        .position(|j| j.pending())
        .unwrap_or_else(|| app.jobs.len().saturating_sub(1));
    let items = app
        .jobs
        .iter()
        .enumerate()
        .filter(|(index, _)| expanded || *index == current)
        .map(|(_, item)| transfer(item));
    let height = if expanded {
        (app.jobs.len() as f32 * 40.).min(app.size.height * 0.27)
    } else {
        40.
    };
    let arrow = if expanded {
        "M6 9l6 6 6-6"
    } else {
        "M6 15l6-6 6 6"
    };
    let toggle = button(
        row![
            icon(arrow, 13, ink),
            title("Trasferimenti", 13),
            text(active.to_string()).size(12).style(muted)
        ]
        .align_y(Center)
        .spacing(7),
    )
    .padding([6, 8])
    .style(quiet)
    .on_press(Message::Set(OptionKey::Queue));
    let items = iced::widget::Column::with_children(items).width(Fill);
    let gutter = iced::Padding::ZERO.right(if expanded { 12 } else { 0 });
    let list = scroller(container(items).padding(gutter));
    column![
        rule::horizontal(1),
        container(
            row![
                container(toggle).padding([5, 0]),
                list.width(Fill).height(height)
            ]
            .spacing(14),
        )
        .padding([5, 10])
        .style(rail)
    ]
    .into()
}

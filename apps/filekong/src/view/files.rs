//! The one-pane and split browsers share the same virtualized rows.
use super::*;
use iced::widget::{column, text::Wrapping};
use update::folders::Folder;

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
        toolbar = toolbar.push(icon_button(EJECT, "Disconnetti", Some(Message::Disconnect)));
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
        frame.into()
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
/// One clickable step of the path, sized to its label.
fn crumb<'a>(label: impl Into<Ui<'a>>, action: Message) -> Ui<'a> {
    button(label)
        .padding([3, 6])
        .style(|theme, status| {
            let mut style = quiet(theme, status);
            style.border = border::rounded(6);
            style
        })
        .on_press(action)
        .into()
}
/// An address field: the root is always one click away, then the innermost folders.
fn crumbs(pane: &Pane, side: Side, width: f32) -> Ui<'_> {
    let open = |path: &Path| Message::Navigate(side, Navigation::Open, path.display().to_string());
    let (glyph, label) = match side {
        Side::Remote => (SERVER, "Radice"),
        Side::Local => ("M4 5h16v11H4zM2 20h20", "Computer"),
    };
    let current = Path::new(&pane.path);
    let folders: Vec<_> = current
        .ancestors()
        .filter_map(|path| Some((path, path.file_name()?.to_string_lossy())))
        .collect();
    let max = match width {
        w if w > 650. => 3,
        w if w > 420. => 2,
        _ => 1,
    };
    let root = icon(glyph, 15, |theme| theme.palette().primary);
    let mut line = row![].align_y(Center);
    line = if folders.is_empty() {
        line.push(crumb(
            row![root, text(label).size(13)].align_y(Center).spacing(7),
            open(Path::new("/")),
        ))
    } else {
        line.push(crumb(root, open(Path::new("/"))))
    };
    let arrow = || {
        icon("M9 6l6 6-6 6", 10, |theme| {
            muted(theme).color.unwrap_or_default()
        })
    };
    if folders.len() > max {
        line = line.push(arrow()).push(text(" … ").size(13).style(muted));
    }
    // Navigation, reload and search take a constant part of a wide pane.
    let used = if width > 530. { 330. } else { 160. };
    let room = ((width - used) / max.min(folders.len()).max(1) as f32 - 24.).max(40.);
    for (index, (path, name)) in folders.iter().take(max).enumerate().rev() {
        let label = text(names::fit(name, room, 13.).into_owned())
            .size(13)
            .wrapping(Wrapping::None);
        // The current folder opens the editable path instead of navigating to itself.
        let action = if index == 0 && side == Side::Remote {
            Message::Action(Action::Path)
        } else {
            open(path)
        };
        line = line.push(arrow()).push(crumb(label, action));
    }
    container(line).width(Fill).clip(true).into()
}
/// Recessed background shared by the address field and other passive wells.
fn well(theme: &Theme) -> container::Style {
    container::background(tone(theme, color!(0xf1f1f4), color!(0x313134)))
        .border(border::rounded(8))
}
/// The search field keeps the native text input and paints its symbol on top.
fn search<'a>(pane: &'a Pane, side: Side, placeholder: &'static str) -> Ui<'a> {
    let field = text_input(placeholder, &pane.query)
        .style(input_style)
        .id(match side {
            Side::Local => "local-search",
            Side::Remote => "search",
        })
        .size(13)
        .padding(iced::Padding::from([6.5, 9.]).left(29))
        .on_input(move |s| Message::Filter(side, s));
    let lens = icon(
        "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0ZM15 15l6 6",
        14,
        |theme| muted(theme).color.unwrap_or_default(),
    );
    iced::widget::stack![
        field,
        container(lens)
            .center_y(Fill)
            .padding(iced::Padding::ZERO.left(9))
    ]
    .into()
}
/// Creates only the visible row widgets, using spacers to maintain the scroll range.
fn table(app: &App, side: Side, width: f32) -> Ui<'_> {
    let Some(p) = app.pane(side) else {
        return space().into();
    };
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
        space().width(5),
        container(
            row![
                crumbs(p, side, width),
                icon_button(
                    "M20 11a8 8 0 1 0-2 7M20 4v7h-7",
                    "Aggiorna",
                    (!p.busy).then(|| go(Navigation::Reload, String::new()))
                )
            ]
            .align_y(Center)
        )
        .center_y(30)
        .padding(iced::Padding::ZERO.left(3))
        .width(Fill)
        .style(well)
    ]
    .align_y(Center);
    let placeholder = match (app.settings.panel, side) {
        (Panel::Split, Side::Local) => "Cerca sul computer",
        (Panel::Split, Side::Remote) => "Cerca sul server",
        _ => "Cerca qui",
    };
    let filter = search(p, side, placeholder);
    let mut top = column![].spacing(6);
    if width > 530. {
        top = top.push(
            path.push(
                container(filter)
                    .width(180)
                    .padding(iced::Padding::ZERO.left(8)),
            ),
        );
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
    // Width left for the name after the icon, the paddings and the optional columns.
    let room = width - 66. - if show_size { 104. } else { 0. } - if show_dates { 135. } else { 0. };
    let mut rows = column![space().height(range.start as f32 * height)];
    for &index in &p.rows[range.clone()] {
        let item = &p.entries[index];
        let selected = p.selected.contains(&index);
        let icon: &'static [u8] = if item.directory {
            include_bytes!("../../assets/folder.svg")
        } else {
            include_bytes!("../../assets/file.svg")
        };
        let short = names::fit(&item.name, room, 14.);
        let whole = matches!(short, std::borrow::Cow::Borrowed(_));
        let mut name: Ui = text(short.into_owned())
            .size(14)
            .wrapping(Wrapping::None)
            .into();
        if !whole {
            name = tooltip(name, text(&item.name).size(12), tooltip::Position::Bottom)
                .padding(6)
                .delay(Duration::from_millis(700))
                .style(hint)
                .into();
        }
        let name = container(name).width(Fill).clip(true);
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

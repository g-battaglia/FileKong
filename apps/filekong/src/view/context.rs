//! Pointer-anchored commands for the selection or the explicitly clicked folder.
use super::*;
use iced::widget::{opaque, pin, stack};
use update::{folders::Folder, tools::Inspect};

/// Menu width in logical window coordinates.
const WIDTH: f32 = 266.;
/// The same height is used for hit targets and edge collision checks.
const ROW_HEIGHT: f32 = 29.;

/// Rendered height of a menu with one divider, including its padding.
fn extent(rows: usize) -> f32 {
    rows as f32 * ROW_HEIGHT + 22.
}

/// Flip the menu before it runs into the right or bottom window edge.
fn position(point: iced::Point, window: iced::Size, rows: usize) -> iced::Point {
    let height = extent(rows);
    let x = if point.x + WIDTH + 8. > window.width {
        point.x - WIDTH
    } else {
        point.x
    };
    let y = if point.y + height + 8. > window.height {
        point.y - height
    } else {
        point.y
    };
    iced::Point::new(x.max(8.), y.max(34.))
}

/// Hand-drawn, single-stroke glyphs share the same grid and baseline in both menus.
fn glyph(action: &Message) -> &'static str {
    match action {
        Message::Open(..) | Message::Navigate(_, Navigation::Open, _) => {
            "M3 7V5h6l3 3h8v3M2 10h20l-3 10H4Z"
        }
        Message::NewFolder(_) => "M2 6V4h7l3 3h10v13H2ZM12 10v7M8.5 13.5h7",
        Message::Copy(Direction::Download) => "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5",
        Message::Copy(Direction::Upload) => "M12 15V3M7 8l5-5 5 5M4 15v5h16v-5",
        Message::CopyPath(_) | Message::Clipboard(_) => "M9 9h12v12H9ZM5 15H3V3h12v2",
        Message::Bookmark(_) => "M5 3h14v18l-7-5-7 5Z",
        Message::Action(Action::Rename) => "M4 16 17 3l4 4L8 20l-5 1ZM14 6l4 4",
        Message::Action(Action::Delete(_)) => "M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7m4-7v7",
        Message::ShowTool(Inspect::Search) => "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0ZM15 15l6 6",
        Message::ShowTool(Inspect::Compare) => "M3 7h17l-4-4M21 17H4l4 4",
        Message::Navigate(_, Navigation::Reload, _) => "M20 11a8 8 0 1 0-2 7M20 4v7h-7",
        _ => "M2 12Q12-3 22 12Q12 27 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
    }
}

/// AppKit-like menu rows: one icon column, one text column, optional shortcut on the right.
fn command<'a>(label: impl Into<String>, action: Message) -> Ui<'a> {
    let destructive = matches!(action, Message::Action(Action::Delete(_)));
    let ink = move |theme: &Theme| {
        if destructive {
            tone(theme, color!(0xb82b26), color!(0xff807a))
        } else {
            theme.palette().text
        }
    };
    let icon = icon(glyph(&action), 16, ink);
    let mut line = row![icon, text(label.into()).size(13).width(Fill)]
        .spacing(9)
        .align_y(Center);
    let shortcut = match action {
        Message::ShowTool(Inspect::Search) if cfg!(target_os = "macos") => Some("⇧⌘F"),
        Message::Navigate(_, Navigation::Reload, _) => Some(if cfg!(target_os = "macos") {
            "⌘R"
        } else {
            "Ctrl+R"
        }),
        _ => None,
    };
    if let Some(key) = shortcut {
        line = line.push(text(key).size(12).style(muted));
    }
    button(container(line).center_y(ROW_HEIGHT))
        .width(Fill)
        .padding([0, 9])
        .on_press(action)
        .style(move |theme, status| {
            let mut style = quiet(theme, status);
            style.border = border::rounded(7);
            style.text_color = ink(theme);
            if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                let tint = if destructive {
                    ink(theme)
                } else {
                    theme.palette().primary
                };
                style.background = Some(
                    tint.scale_alpha(if status == button::Status::Pressed {
                        0.3
                    } else {
                        0.18
                    })
                    .into(),
                );
            }
            style
        })
        .into()
}

/// Hairline separating groups of related commands.
fn divider<'a>() -> Ui<'a> {
    container(container(space().height(1).width(Fill)).style(|t| container::background(line(t))))
        .padding([4, 9])
        .into()
}

/// Toggle a bookmark without first opening the folder.
fn bookmark<'a>(app: &App, path: &RemotePath) -> Ui<'a> {
    let server = app.tabs[app.active].access.profile.id();
    let pinned = app
        .library
        .bookmarks
        .iter()
        .any(|b| b.server == server && b.path == *path);
    command(
        if pinned {
            "Rimuovi dai preferiti"
        } else {
            "Aggiungi ai preferiti"
        },
        Message::Bookmark(path.clone()),
    )
}

/// A blank-area click must never expose a destructive command for an old selection.
fn directory<'a>(app: &App, folder: &Folder) -> Vec<Ui<'a>> {
    let side = folder.side();
    let current = app
        .pane(side)
        .is_some_and(|pane| pane.path == folder.path());
    let mut items = Vec::new();
    if !current {
        items.push(command(
            "Apri cartella",
            Message::Navigate(side, Navigation::Open, folder.path().into()),
        ));
    }
    if folder.supports_creation(&app.tabs[app.active].access.profile) {
        items.push(command(
            "Nuova cartella…",
            Message::NewFolder(folder.clone()),
        ));
    }
    if current && side == Side::Remote {
        items.push(command("Carica file…", Message::Copy(Direction::Upload)));
    }
    if current {
        items.push(command(
            "Aggiorna",
            Message::Navigate(side, Navigation::Reload, String::new()),
        ));
    }
    items.push(divider());
    items.push(command(
        "Copia percorso",
        Message::CopyPath(folder.path().into()),
    ));
    if let Folder::Remote(path) = folder {
        items.push(bookmark(app, path));
    }
    items.push(command(
        if app.settings.hidden {
            "Nascondi file nascosti"
        } else {
            "Mostra file nascosti"
        },
        Message::Set(OptionKey::Hidden),
    ));
    items
}

/// A folder row can receive a new child without replacing the current listing.
fn selection<'a>(app: &App, side: Side) -> Vec<Ui<'a>> {
    let Some(pane) = app.pane(side).filter(|p| !p.selected.is_empty()) else {
        return vec![];
    };
    let local = side == Side::Local;
    let count = pane.selected.len();
    let mut items = Vec::new();
    if let Some(entry) = pane.one()
        && !entry.link
    {
        if let Some(folder) = Folder::from_pane(side, pane).and_then(|p| p.child(entry)) {
            if let Some(index) = pane.selected.first() {
                items.push(command("Apri cartella", Message::Open(side, *index)));
            }
            if folder.supports_creation(&app.tabs[app.active].access.profile) {
                items.push(command(
                    "Nuova sottocartella…",
                    Message::NewFolder(folder.clone()),
                ));
            }
            if let Folder::Remote(path) = folder {
                items.push(bookmark(app, &path));
            }
        } else if !local && !entry.directory {
            items.push(command(
                "Anteprima",
                Message::Inspect(update::tools::Inspect::Preview),
            ));
        }
    }
    if !pane.selected.iter().any(|i| pane.entries[*i].link) {
        items.push(if local {
            command("Carica", Message::Copy(Direction::Upload))
        } else {
            command("Scarica", Message::Copy(Direction::Download))
        });
    }
    items.push(command(
        if count == 1 {
            "Copia percorso"
        } else {
            "Copia percorsi"
        },
        Message::Clipboard(side),
    ));
    if !local && count == 1 {
        items.push(command("Rinomina…", Message::Action(Action::Rename)));
    }
    let label = match (local, count) {
        (true, _) => "Sposta nel Cestino…".into(),
        (false, 1) => "Elimina…".into(),
        (false, n) => format!("Elimina {n} elementi…"),
    };
    items.push(divider());
    items.push(command(label, Message::Action(Action::Delete(side))));
    items
}

/// The toolbar identifies the target before showing any destructive command. The
/// search and comparison group operates on the open directory, not the selected file.
fn toolbar<'a>(app: &App) -> Vec<Ui<'a>> {
    let pane = &app.tabs[app.active].pane;
    let Some(folder) = Folder::from_pane(Side::Remote, pane) else {
        return vec![];
    };
    let name = match (pane.selected.len(), pane.one()) {
        (_, Some(entry)) => entry.name.clone(),
        (0, _) => Path::new(folder.path())
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&app.tabs[app.active].access.profile.host)
            .to_owned(),
        (n, _) => format!("{n} elementi selezionati"),
    };
    let header = container(title(name, 12).style(muted).wrapping(text::Wrapping::None))
        .clip(true)
        .width(Fill)
        .padding([6, 10]);
    let mut items = vec![header.into()];
    if pane.selected.is_empty() {
        items.extend(directory(app, &folder));
    } else {
        items.extend(selection(app, Side::Remote));
    }
    items.extend([
        divider(),
        command(
            "Cerca nelle sottocartelle…",
            Message::ShowTool(Inspect::Search),
        ),
        command("Confronta cartelle…", Message::ShowTool(Inspect::Compare)),
    ]);
    items
}

/// Preserve the underlying widget tree on open, and prevent clicks through the overlay.
pub(super) fn overlay<'a>(app: &App, base: Ui<'a>) -> Ui<'a> {
    let layers = stack![base];
    let Some((menu, point)) = app
        .menu
        .as_ref()
        .filter(|_| app.page == Page::Files && app.active < app.tabs.len())
    else {
        return layers.into();
    };
    let items = match menu {
        Menu::Actions => toolbar(app),
        Menu::Selection(side) => selection(app, *side),
        Menu::Directory(folder) => directory(app, folder),
    };
    if items.is_empty() {
        return layers.into();
    }
    let anchor = if matches!(menu, Menu::Actions) {
        // The toolbar is 50 points tall. Keep the right edge near the ellipsis.
        iced::Point::new(
            (point.x + 18. - WIDTH).clamp(8., (app.size.width - WIDTH - 8.).max(8.)),
            46.,
        )
    } else {
        position(*point, app.size, items.len() - 1)
    };
    let panel = container(iced::widget::Column::with_children(items))
        .padding(6)
        .width(WIDTH)
        .style(|theme: &Theme| container::Style {
            background: Some(tone(theme, color!(0xfafafb), color!(0x323235)).into()),
            border: border::rounded(13).width(0.9).color(line(theme)),
            shadow: iced::Shadow {
                color: Color::BLACK.scale_alpha(0.24),
                offset: iced::Vector::new(0., 5.),
                blur_radius: 16.,
            },
            ..Default::default()
        });
    let outside = mouse_area(space().width(Fill).height(Fill))
        .on_press(Message::CloseMenu)
        .on_right_press(Message::CloseMenu)
        .on_scroll(|_| Message::CloseMenu);
    layers
        .push(opaque(outside))
        .push(pin(opaque(panel)).position(anchor))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    /// The last file remains actionable even at the bottom-right window corner.
    fn menu_stays_on_screen() {
        let size = iced::Size::new(740., 500.);
        let p = position(iced::Point::new(739., 499.), size, 5);
        assert!(p.x + WIDTH <= size.width && p.y + extent(5) <= size.height && p.y >= 34.);
    }
}

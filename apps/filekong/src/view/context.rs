//! Pointer-anchored commands for the selection or the explicitly clicked folder.
use super::*;
use iced::widget::{opaque, pin, stack};
use update::folders::Folder;

/// Menu width in logical window coordinates.
const WIDTH: f32 = 222.;

/// Flip the menu before it runs into the right or bottom window edge.
fn position(point: iced::Point, window: iced::Size, rows: usize) -> iced::Point {
    let height = rows as f32 * 30. + 22.;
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

/// Keep the highlight and destructive color independent of the desktop accent.
fn command<'a>(label: impl Into<String>, action: Message) -> Ui<'a> {
    let destructive = matches!(action, Message::Action(Action::Delete(_)));
    button(text(label.into()).size(13))
        .width(Fill)
        .padding([5, 11])
        .on_press(action)
        .style(move |theme: &Theme, status| {
            let mut style = quiet(theme, status);
            style.border = border::rounded(7);
            if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                style.background = Some(color!(0x006ee6).into());
                style.text_color = Color::WHITE;
            } else if destructive {
                style.text_color = tone(theme, color!(0xc72820), color!(0xff7971));
            }
            style
        })
        .into()
}

/// Hairline separating groups of related commands.
fn divider<'a>() -> Ui<'a> {
    container(rule::horizontal(1)).padding([4, 8]).into()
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
        Menu::Selection(side) => selection(app, *side),
        Menu::Directory(folder) => directory(app, folder),
    };
    if items.is_empty() {
        return layers.into();
    }
    let anchor = position(*point, app.size, items.len() - 1);
    let panel = container(iced::widget::Column::with_children(items))
        .padding(6)
        .width(WIDTH)
        .style(|theme: &Theme| container::Style {
            background: Some(tone(theme, color!(0xf9f9fb), color!(0x363639)).into()),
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
        assert!(p.x + WIDTH <= size.width && p.y + 170. <= size.height && p.y >= 34.);
    }
}

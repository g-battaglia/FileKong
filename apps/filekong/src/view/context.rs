//! Pointer-anchored file actions, without replacing the underlying browser tree.
use super::*;
use iced::widget::{column, opaque, pin, stack};

/// Menu width in logical window coordinates.
const WIDTH: f32 = 222.;

/// Keep the complete menu inside the content area, including the last visible row.
fn position(point: iced::Point, window: iced::Size, rows: usize) -> iced::Point {
    let height = rows as f32 * 30. + 20.;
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

/// Native-style menu highlight with a separate destructive action below the divider.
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

/// The transparent dismissal layer prevents a click outside from opening another file.
pub(super) fn overlay<'a>(app: &App, base: Ui<'a>) -> Ui<'a> {
    let layers = stack![base];
    let Some((side, point)) = app.menu.filter(|_| app.page == Page::Files) else {
        return layers.into();
    };
    let Some(pane) = app.pane(side).filter(|p| !p.selected.is_empty()) else {
        return layers.into();
    };
    let local = side == Side::Local;
    let count = pane.selected.len();
    let mut actions = Vec::new();
    if let Some(entry) = pane.one()
        && !entry.link
    {
        if entry.directory
            && let Some(index) = pane.selected.first()
        {
            actions.push(command("Apri cartella", Message::Open(side, *index)));
        } else if !local {
            actions.push(command(
                "Anteprima",
                Message::Inspect(update::tools::Inspect::Preview),
            ));
        }
    }
    let direction = if local {
        Direction::Upload
    } else {
        Direction::Download
    };
    if !pane.selected.iter().any(|i| pane.entries[*i].link) {
        actions.push(command(
            if local { "Carica" } else { "Scarica" },
            Message::Copy(direction),
        ));
    }
    actions.push(command(
        if count == 1 {
            "Copia percorso"
        } else {
            "Copia percorsi"
        },
        Message::Clipboard(side),
    ));
    if !local && count == 1 {
        actions.push(command("Rinomina…", Message::Action(Action::Rename)));
    }
    let anchor = position(point, app.size, actions.len() + 1);
    let delete = match (local, count) {
        (true, _) => "Sposta nel Cestino…".to_string(),
        (false, 1) => "Elimina…".to_string(),
        (false, n) => format!("Elimina {n} elementi…"),
    };
    let menu = column![
        iced::widget::Column::with_children(actions),
        container(rule::horizontal(1)).padding([4, 8]),
        command(delete, Message::Action(Action::Delete(side)))
    ];
    let panel = container(menu)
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

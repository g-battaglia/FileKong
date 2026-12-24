//! Finder-style sidebar: the disclosure triangle and the folder name have separate targets.
use super::*;
use iced::widget::{column, text::Wrapping};
use update::folders::Folder;

/// Source-list toggle: a window with a separate leading column.
const SIDEBAR_ICON: &str = "M4 4h16q2 0 2 2v12q0 2-2 2H4q-2 0-2-2V6q0-2 2-2ZM9 4v16M5 8h1M5 11h1";

/// Always accessible, even when the sidebar is hidden.
pub(super) fn toggle<'a>() -> Ui<'a> {
    icon_button(
        SIDEBAR_ICON,
        "Barra laterale",
        Some(Message::Set(OptionKey::Sidebar)),
    )
}

/// Small section heading aligned with the disclosure controls.
fn section<'a>(caption: &str) -> Ui<'a> {
    container(title(caption, 12).style(muted))
        .padding(iced::Padding::from([5, 10]).top(10))
        .into()
}

/// Open a known directory with a click. Secondary click leaves the main pane untouched.
fn destination<'a>(app: &App, path: &RemotePath, label: Ui<'a>) -> Ui<'a> {
    let context = Message::DirectoryMenu(Folder::Remote(path.clone()));
    let action = if cfg!(target_os = "macos") && app.modifiers.control() {
        context.clone()
    } else {
        Message::Navigate(Side::Remote, Navigation::Open, path.as_str().to_owned())
    };
    let target = button(label)
        .width(Fill)
        .height(tree::HEIGHT)
        .clip(true)
        .padding([0, 4])
        .style(quiet)
        .on_press(action);
    mouse_area(target).on_right_press(context).into()
}

/// Clip long names in the rail and reveal the full path on hover.
fn label<'a>(path: &RemotePath, icon: Ui<'a>, name: &str, indent: f32) -> Ui<'a> {
    let caption = container(
        text(names::fit(name, SIDEBAR as f32 - 56. - indent, 13.).into_owned())
            .size(13)
            .wrapping(Wrapping::None),
    )
    .width(Fill)
    .clip(true);
    let content = row![icon, caption]
        .align_y(Center)
        .spacing(7)
        .height(tree::HEIGHT);
    tooltip(
        content,
        text(path.as_str().to_string()).size(12),
        tooltip::Position::Right,
    )
    .padding(6)
    .delay(Duration::from_millis(750))
    .style(hint)
    .into()
}

/// A separate hit area lets users inspect a subtree without replacing the right pane.
fn branch<'a>(app: &App, tab: &Tab, path: &RemotePath, depth: usize) -> Ui<'a> {
    let arrow: Ui = if tab.tree.loading(path) {
        text("…").size(12).style(muted).into()
    } else {
        let points = if tab.tree.expanded(path) {
            "2,4 6,8 10,4"
        } else {
            "4,2 8,6 4,10"
        };
        let svg_data = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><polyline points="{points}" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
        );
        svg(svg::Handle::from_memory(svg_data.into_bytes()))
            .width(11)
            .height(11)
            .style(|theme, _| svg::Style {
                color: muted(theme).color,
            })
            .into()
    };
    let disclosure = button(container(arrow).center(20))
        .padding(0)
        .style(quiet)
        .on_press(Message::Branch(path.clone()));
    let (icon, name) = if depth == 0 {
        (connections::symbol(SERVER, false), "Radice")
    } else {
        (
            svg(svg::Handle::from_memory(
                &include_bytes!("../../assets/folder.svg")[..],
            ))
            .width(18)
            .height(17)
            .into(),
            path.name(),
        )
    };
    let selected = tab.pane.path == path.as_str();
    let indent = depth.min(7) as f32 * 12.;
    let row = row![
        space().width(indent),
        disclosure,
        destination(app, path, label(path, icon, name, 20. + indent))
    ]
    .align_y(Center)
    .height(tree::HEIGHT);
    container(row)
        .width(Fill)
        .style(move |theme| {
            if selected {
                container::background(tone(theme, color!(0xd5e4fa), color!(0x344e6c)))
                    .border(border::rounded(7))
            } else {
                container::Style::default()
            }
        })
        .into()
}

/// Build only the visible portion of a potentially very large remote hierarchy.
fn outline<'a>(app: &App, tab: &Tab) -> Ui<'a> {
    let entries = &tab.tree.rows;
    let count = entries.len();
    let capacity = (app.size.height / tree::HEIGHT).ceil() as usize + 17;
    let start = ((app.tree_offset / tree::HEIGHT) as usize)
        .saturating_sub(8)
        .min(count.saturating_sub(capacity));
    let end = (start + capacity).min(count);
    let mut rows = column![space().height(start as f32 * tree::HEIGHT)];
    for (path, depth) in &entries[start..end] {
        rows = rows.push(branch(app, tab, path, *depth));
    }
    rows = rows.push(space().height((count - end) as f32 * tree::HEIGHT));
    scroller(rows.width(Fill))
        .id("folder-tree")
        .height(Fill)
        .on_scroll(|v| Message::TreeScroll(v.absolute_offset().y))
        .into()
}

/// The connection and its eject button stay in place while the folders below scroll.
fn server<'a>(profile: &Profile) -> Ui<'a> {
    let insecure = profile.protocol.insecure();
    let mode = if insecure || profile.user.is_empty() {
        profile.protocol.to_string()
    } else {
        format!("{} · {}", profile.protocol, profile.user)
    };
    let address = format!("{}:{}", profile.host, profile.port);
    let room = SIDEBAR as f32 - 104.;
    let caption = column![
        title(names::fit(&profile.host, room, 13.), 13).wrapping(Wrapping::None),
        text(names::fit(&mode, room, 11.5).into_owned())
            .size(11.5)
            .wrapping(Wrapping::None)
            .style(move |theme| if insecure {
                text::Style {
                    color: Some(tone(theme, color!(0xb25900), color!(0xffb14a))),
                }
            } else {
                muted(theme)
            })
    ]
    .spacing(1);
    let caption = tooltip(
        container(caption).width(Fill).clip(true),
        text(address).size(12),
        tooltip::Position::Bottom,
    )
    .padding(6)
    .delay(Duration::from_millis(750))
    .style(hint);
    container(
        row![
            connections::symbol(SERVER, false),
            caption,
            icon_button(EJECT, "Disconnetti", Some(Message::Disconnect))
        ]
        .align_y(Center)
        .spacing(9),
    )
    .padding(iced::Padding::from([6, 4]).left(10))
    .style(|theme| {
        container::background(tone(theme, Color::WHITE, color!(0x39393c)))
            .border(border::rounded(10).width(0.8).color(line(theme)))
    })
    .into()
}

/// A single continuous surface underneath native macOS window controls.
pub(super) fn sidebar<'a>(app: &App, tab: &Tab) -> Ui<'a> {
    let profile = &tab.access.profile;
    let id = profile.id();
    let header = row![drag_area(space()), toggle()]
        .align_y(Center)
        .height(50);
    let home = connections::symbol("M3 10 12 3l9 7M5 9v11h5v-6h4v6h5V9", false);
    let mut shortcuts = column![destination(
        app,
        &profile.folder,
        label(&profile.folder, home, "Inizio", 0.)
    )];
    for b in app.library.bookmarks.iter().filter(|b| b.server == id) {
        let icon = connections::symbol("M12 2 15 8l7 1-5 5 1 7-6-3-6 3 1-7-5-5 7-1Z", false);
        let name = if b.path.name().is_empty() {
            "Radice"
        } else {
            b.path.name()
        };
        shortcuts = shortcuts.push(destination(app, &b.path, label(&b.path, icon, name, 0.)));
    }
    let connect = button(
        row![
            connections::symbol("M12 5v14M5 12h14", false),
            text("Nuova connessione").size(13)
        ]
        .spacing(7)
        .align_y(Center),
    )
    .width(Fill)
    .padding([7, 6])
    .style(quiet)
    .on_press(Message::Form(None));
    let rail = container(column![
        header,
        server(profile),
        section("Preferiti"),
        container(scroller(shortcuts)).max_height(87),
        section("Cartelle"),
        outline(app, tab),
        rule::horizontal(1),
        container(connect).padding(iced::Padding::ZERO.top(5))
    ])
    .padding(iced::Padding::from([0, 10]).bottom(5))
    .width(Fill)
    .height(Fill)
    .style(rail);
    row![rail, rule::vertical(1)]
        .width(SIDEBAR)
        .height(Fill)
        .into()
}

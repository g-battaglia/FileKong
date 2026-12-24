//! Shared desktop widgets and window chrome. All sizes are in logical pixels.
use super::*;
use iced::{
    Alignment::Center,
    Color,
    Length::{Fill, FillPortion},
    alignment::Horizontal::Right,
    border, color,
    widget::{
        button, checkbox, column, container, mouse_area, pick_list, progress_bar, row, rule,
        scrollable, space, svg, text, text_input, tooltip,
    },
};
use std::path::Path;

mod connections;
mod context;
mod files;
mod names;
mod outline;
mod sheets;
mod tools;
mod transfers;

/// The same width is used when the sidebar is embedded in the browser.
const SIDEBAR: u32 = 224;
/// One native Iced widget tree, never web content.
type Ui<'a> = Element<'a, Message>;

/// Three sliders: preferences for the current window.
const SLIDERS: &str =
    "M3 6h5m4 0h9M3 12h11m4 0h3M3 18h4m4 0h10M8 4v4h4V4ZM14 10v4h4v-4ZM7 16v4h4v-4Z";
/// Eject symbol, the desktop convention for leaving a mounted server.
const EJECT: &str = "M12 5 4.5 14h15ZM4.5 19h15";
/// A server, or the topmost folder it exposes.
const SERVER: &str = "M4 3h16v7H4zM4 14h16v7H4zM7 6.5h1M7 17.5h1";
/// Closes or cancels the item it belongs to.
const CROSS: &str = "M6 6l12 12M18 6 6 18";

/// Selects semantic surface colors without hard-coding one appearance.
fn tone(theme: &Theme, light: Color, dark: Color) -> Color {
    if theme.extended_palette().is_dark {
        dark
    } else {
        light
    }
}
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

/// Original app mark; Iced caches the SVG by its contents.
fn logo<'a>(size: u32) -> Ui<'a> {
    svg(svg::Handle::from_memory(
        &include_bytes!("../assets/kong.svg")[..],
    ))
    .width(size)
    .height(size)
    .into()
}
/// Consistent typographic hierarchy without redistributing system fonts.
fn title<'a>(label: impl Into<String>, size: u32) -> iced::widget::Text<'a> {
    text(label.into()).size(size).font(iced::Font {
        weight: iced::font::Weight::Semibold,
        ..UI_FONT
    })
}
/// Single-stroke glyphs on a shared 24-unit grid, independent of platform font coverage.
fn icon<'a>(path: &str, size: u32, ink: impl Fn(&Theme) -> Color + 'a) -> Ui<'a> {
    let source = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{path}" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    svg(svg::Handle::from_memory(source.into_bytes()))
        .width(size)
        .height(size)
        .style(move |theme, _| svg::Style {
            color: Some(ink(theme)),
        })
        .into()
}
/// Toolbar glyphs stay neutral, so the accent is left to selection and default actions.
fn ink(theme: &Theme) -> Color {
    tone(theme, color!(0x4a4b52), color!(0xd2d2d7))
}
/// An outline icon with a delayed, descriptive tooltip. `None` renders a disabled control.
fn icon_button<'a>(path: &str, label: &'static str, action: Option<Message>) -> Ui<'a> {
    let enabled = action.is_some();
    let glyph = icon(path, 18, move |theme| {
        // The SVG tint ignores alpha, so the disabled state needs an opaque color.
        if enabled {
            ink(theme)
        } else {
            tone(theme, color!(0xbcbcc3), color!(0x646469))
        }
    });
    tooltip(
        button(glyph)
            .padding([6, 7])
            .style(quiet)
            .on_press_maybe(action),
        text(label).size(12),
        tooltip::Position::Bottom,
    )
    .padding(6)
    .gap(3)
    .delay(Duration::from_millis(450))
    .style(hint)
    .into()
}
/// Tooltips float above the rail, so they need their own edge.
fn hint(theme: &Theme) -> container::Style {
    rail(theme).border(border::rounded(6).width(0.8).color(line(theme)))
}
/// Slim overlay scrollbars without the toolkit's permanently visible track.
fn scroller<'a>(content: impl Into<Ui<'a>>) -> iced::widget::Scrollable<'a, Message> {
    let bar = scrollable::Scrollbar::new().width(9).scroller_width(6);
    scrollable(content)
        .direction(scrollable::Direction::Vertical(bar))
        .style(|theme, status| {
            let mut style = scrollable::default(theme, status);
            let active = !matches!(status, scrollable::Status::Active { .. });
            let thumb = tone(theme, Color::BLACK, Color::WHITE);
            style.vertical_rail.background = None;
            style.vertical_rail.scroller.background =
                thumb.scale_alpha(if active { 0.38 } else { 0.2 }).into();
            style.vertical_rail.scroller.border = border::rounded(3);
            style
        })
}
/// A secondary label suitable for the sidebar and grouped forms.
fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tone(theme, color!(0x62646d), color!(0xb1b2ba))),
    }
}
/// Low-contrast chrome keeps the file list on the foremost surface.
fn rail(theme: &Theme) -> container::Style {
    container::background(tone(theme, color!(0xf0f0f3), color!(0x2b2b2e)))
}
/// Thin separators instead of the toolkit's default high-contrast outline.
fn line(theme: &Theme) -> Color {
    tone(
        theme,
        Color::BLACK.scale_alpha(0.13),
        Color::WHITE.scale_alpha(0.13),
    )
}
/// Rounded input wells with a clear accent ring only while editing.
fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = text_input::default(theme, status);
    let focused = matches!(status, text_input::Status::Focused { .. });
    style.background = tone(theme, Color::WHITE, color!(0x404043)).into();
    style.border = border::rounded(8)
        .color(if focused {
            theme.palette().primary.scale_alpha(0.84)
        } else {
            line(theme)
        })
        .width(if focused { 2.0 } else { 0.8 });
    style.placeholder = tone(theme, color!(0x868690), color!(0xb1b1b7));
    style
}
/// A pop-up button uses the same corner curvature as adjacent text fields.
fn popup(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let mut style = pick_list::default(theme, status);
    style.background = tone(theme, color!(0xf4f4f6), color!(0x48484b)).into();
    style.border = border::rounded(8).width(0.8).color(line(theme));
    style.handle_color = theme.palette().primary;
    style
}
/// A small square with a continuous-looking radius, separate from pill buttons.
fn check(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let mut style = checkbox::primary(theme, status);
    style.border.radius = 4.5.into();
    style
}
/// Quiet controls get a rounded tracking area on hover.
fn quiet(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = button::text(theme, status);
    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        style.background = Some(
            tone(
                theme,
                Color::BLACK.scale_alpha(0.065),
                Color::WHITE.scale_alpha(0.1),
            )
            .into(),
        );
    }
    style.border = border::rounded(10);
    style
}
/// Filled, capsule-shaped default and auxiliary actions.
fn capsule(theme: &Theme, status: button::Status, accent: bool) -> button::Style {
    let pressed = status == button::Status::Pressed;
    let mut background = if accent {
        tone(theme, color!(0x006ce3), color!(0x087cf0))
    } else {
        tone(theme, color!(0xe5e5e9), color!(0x454548))
    };
    if pressed {
        background = background.scale_alpha(0.72);
    } else if status == button::Status::Hovered {
        background = background.scale_alpha(0.9);
    }
    let mut label = if accent {
        Color::WHITE
    } else {
        theme.palette().text
    };
    if status == button::Status::Disabled {
        background = background.scale_alpha(0.45);
        label = label.scale_alpha(0.4);
    }
    button::Style {
        background: Some(background.into()),
        text_color: label,
        border: border::rounded(18),
        ..Default::default()
    }
}
/// Standard secondary toolbar command.
fn tool<'a>(label: impl Into<String>, action: Message) -> Ui<'a> {
    button(text(label.into()).size(13))
        .padding([6, 10])
        .style(quiet)
        .on_press(action)
        .into()
}
/// Capsule button whose disabled state keeps its place in the layout.
fn command<'a>(label: impl Into<String>, action: Option<Message>, accent: bool) -> Ui<'a> {
    let label = if accent {
        title(label, 13)
    } else {
        text(label.into()).size(13)
    };
    button(label)
        .padding([6, 14])
        .style(move |t, s| capsule(t, s, accent))
        .on_press_maybe(action)
        .into()
}
/// Default dialog action with a predictable hit target.
fn primary<'a>(label: &'static str, action: Message) -> Ui<'a> {
    command(label, Some(action), true)
}
/// Secondary dialog action.
fn secondary<'a>(label: &'static str, action: Message) -> Ui<'a> {
    command(label, Some(action), false)
}
/// Cancel without submitting a draft.
fn back<'a>() -> Ui<'a> {
    secondary("Indietro", Message::Back)
}
/// A draggable region below the native traffic lights, never fake window buttons.
fn drag_area<'a>(content: impl Into<Ui<'a>>) -> Ui<'a> {
    mouse_area(container(content).width(Fill).center_y(44))
        .on_press(Message::Drag)
        .on_double_click(Message::Zoom)
        .into()
}
/// A card floating over the dimmed window it was opened from. Diagnostics stay inside it.
fn sheet<'a>(
    app: &'a App,
    caption: impl Into<String>,
    width: u32,
    content: impl Into<Ui<'a>>,
    actions: impl Into<Ui<'a>>,
) -> Ui<'a> {
    let mut body = column![title(caption, 17), content.into()].spacing(14);
    if let Some(notice) = &app.notice {
        body = body.push(text(notice).size(13).style(text::danger));
    }
    let card = container(body.push(actions))
        .width(width)
        .padding(22)
        .style(|theme: &Theme| container::Style {
            background: Some(tone(theme, color!(0xfafafb), color!(0x323235)).into()),
            border: border::rounded(17).width(1).color(line(theme)),
            shadow: iced::Shadow {
                color: Color::BLACK.scale_alpha(0.24),
                offset: iced::Vector::new(0., 7.),
                blur_radius: 22.,
            },
            ..Default::default()
        });
    // Capture every pointer press, including clicks on the dimmed window.
    iced::widget::opaque(
        container(card)
            .center(Fill)
            .padding(16)
            .style(|_| container::background(Color::BLACK.scale_alpha(0.27))),
    )
}
/// Render the current window, then at most one sheet above it.
pub(super) fn window(app: &App) -> Ui<'_> {
    let sheet = match app.page {
        Page::Connect | Page::Files => None,
        Page::View { .. } => Some(sheets::preferences(app)),
        Page::Tools(kind) => Some(tools::sheet_for(app, kind)),
        Page::Action(action) => Some(sheets::action(app, action)),
        Page::Closing => Some(sheets::closing(app)),
    };
    let connecting =
        app.tabs.is_empty() || matches!(app.page, Page::Connect | Page::View { connection: true });
    let mut body = if connecting {
        connections::page(app)
    } else {
        files::browser(app)
    };
    if sheet.is_some() {
        body = body.map(|_| Message::Tick);
    }
    let mut frame = column![container(body).width(Fill).height(Fill)];
    if let Some(notice) = app.notice.as_ref().filter(|_| sheet.is_none()) {
        frame = frame.push(
            container(
                row![
                    text(notice).size(13).width(Fill),
                    tool("Chiudi", Message::Dismiss)
                ]
                .align_y(Center),
            )
            .padding([6, 14])
            .style(rail),
        );
    }
    if !connecting && !app.jobs.is_empty() {
        frame = frame.push(transfers::panel(app));
    }
    // Keep the browser at the same widget-tree position while a sheet is open.
    // This preserves scroll offsets in both panes and the directory outline.
    match sheet {
        Some(sheet) => iced::widget::stack![frame, sheet].into(),
        None => context::overlay(app, frame.into()),
    }
}

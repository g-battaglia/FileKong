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
        scrollable, space, svg, text, text_input,
    },
};
use std::path::Path;

mod connections;
mod context;
mod files;
mod outline;
mod tools;

/// The same width is used when the sidebar is embedded in the browser.
const SIDEBAR: u32 = 224;
/// One native Iced widget tree, never web content.
type Ui<'a> = Element<'a, Message>;

/// Selects semantic surface colors without hard-coding one appearance.
fn tone(theme: &Theme, light: Color, dark: Color) -> Color {
    if theme.extended_palette().is_dark {
        dark
    } else {
        light
    }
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
        ..iced::Font::DEFAULT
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
    button::Style {
        background: Some(background.into()),
        text_color: if accent {
            Color::WHITE
        } else {
            theme.palette().text
        },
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
/// Default dialog action with a predictable hit target.
fn primary<'a>(label: &'static str, action: Message) -> Ui<'a> {
    button(title(label, 13))
        .padding([7, 19])
        .style(|t, s| capsule(t, s, true))
        .on_press(action)
        .into()
}
/// Secondary dialog action.
fn secondary<'a>(label: &'static str, action: Message) -> Ui<'a> {
    button(text(label).size(13))
        .padding([7, 15])
        .style(|t, s| capsule(t, s, false))
        .on_press(action)
        .into()
}
/// Mutually exclusive presentation choices.
fn choice<'a>(label: &'static str, active: bool, setting: OptionKey) -> Ui<'a> {
    button(text(label).size(13))
        .padding([6, 13])
        .style(move |t, s| capsule(t, s, active))
        .on_press(Message::Set(setting))
        .into()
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
/// Render the active page and reserve native titlebar space for secondary pages.
pub(super) fn window(app: &App) -> Ui<'_> {
    let body = match app.page {
        Page::Connect => connections::page(app),
        Page::Files => files::browser(app),
        Page::View => preferences(app),
        Page::Action(_) => files::browser(app).map(|_| Message::Tick),
        Page::Tools => tools::page(app),
        Page::Closing => {
            let description = "Puoi attendere o salvare la coda. I trasferimenti interrotti dovranno essere riavviati manualmente.";
            let buttons = row![back(), primary("Salva la coda ed esci", Message::Exit)].spacing(8);
            container(
                column![
                    title("Trasferimenti in corso", 20),
                    text(description),
                    buttons
                ]
                .spacing(18)
                .width(440),
            )
            .center(Fill)
            .into()
        }
    };
    let mut frame = column![];
    if cfg!(target_os = "macos")
        && !matches!(app.page, Page::Connect | Page::Files | Page::Action(_))
    {
        frame = frame.push(drag_area(space()));
    }
    frame = frame.push(container(body).width(Fill).height(Fill));
    if let Some(notice) = &app.notice
        && !matches!(app.page, Page::Action(_))
    {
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
    if matches!(app.page, Page::Files | Page::Action(_)) && !app.jobs.is_empty() {
        frame = frame.push(files::queue(app));
    }
    // Keep the browser at the same widget-tree position while a sheet is open.
    // This preserves scroll offsets in both panes and the directory outline.
    if let Page::Action(action) = app.page {
        return iced::widget::stack![frame, dialog(app, action)].into();
    }
    context::overlay(app, frame.into())
}

/// Keeps appearance controls out of the everyday toolbar.
fn preferences(app: &App) -> Ui<'_> {
    let s = &app.settings;
    let mut options = column![
        row![
            title("Vista e trasferimenti", 21),
            space().width(Fill),
            back()
        ]
        .align_y(Center),
        title("Tema", 14),
        row![
            choice(
                "Sistema",
                s.theme == Appearance::System,
                OptionKey::Theme(Appearance::System)
            ),
            choice(
                "Chiaro",
                s.theme == Appearance::Light,
                OptionKey::Theme(Appearance::Light)
            ),
            choice(
                "Scuro",
                s.theme == Appearance::Dark,
                OptionKey::Theme(Appearance::Dark)
            )
        ]
        .spacing(6),
        title("Spazio di lavoro", 14),
        row![
            choice(
                "Solo server",
                s.panel == Panel::Single,
                OptionKey::Panel(Panel::Single)
            ),
            choice(
                "Affianca",
                s.panel == Panel::Split,
                OptionKey::Panel(Panel::Split)
            ),
            choice(
                "Dettagli",
                s.panel == Panel::Info,
                OptionKey::Panel(Panel::Info)
            )
        ]
        .spacing(6)
    ]
    .spacing(14)
    .width(460);
    if s.panel == Panel::Split {
        options = options.push(
            row![
                text("Pannello locale").size(13),
                iced::widget::slider(25..=75, s.split, |v| Message::Set(OptionKey::Split(v))),
                text(format!("{}%", s.split)).size(13)
            ]
            .align_y(Center)
            .spacing(12),
        );
    }
    for (label, value, key) in [
        ("Albero delle cartelle", s.sidebar, OptionKey::Sidebar),
        ("Righe compatte", s.compact, OptionKey::Compact),
        ("Mostra file nascosti", s.hidden, OptionKey::Hidden),
        ("Colonna dimensione", s.sizes, OptionKey::Sizes),
        ("Colonna modifica", s.dates, OptionKey::Dates),
        ("Espandi trasferimenti", s.queue, OptionKey::Queue),
    ] {
        options = options.push(
            checkbox(value)
                .size(15)
                .style(check)
                .label(label)
                .text_size(14)
                .on_toggle(move |_| Message::Set(key)),
        );
    }
    options = options.push(rule::horizontal(1)).push(
        row![
            text("Trasferimenti simultanei per server")
                .size(14)
                .width(Fill),
            pick_list(
                [1, 2, 3, 4, 5, 6, 7, 8],
                Some(s.parallel),
                |v| Message::Set(OptionKey::Parallel(v))
            )
            .style(popup)
            .text_size(13)
        ]
        .align_y(Center),
    );
    options = options.push(
        row![
            text("KiB/s per file (0 = illimitati)").size(14).width(Fill),
            pick_list(
                [0, 128, 512, 1024, 4096, 8192, 16384],
                Some(s.bandwidth),
                |v| Message::Set(OptionKey::Limit(v))
            )
            .style(popup)
            .text_size(13)
        ]
        .align_y(Center),
    );
    options = options.push(row![
        tool("Ripristina vista", Message::Set(OptionKey::Reset)),
        space().width(Fill),
        primary("Fine", Message::Back)
    ]);
    scrollable(container(options).center_x(Fill).padding(24)).into()
}

/// Destructive commands name the target and require a second action.
fn dialog(app: &App, action: Action) -> Ui<'_> {
    let (caption, ok) = match action {
        Action::Folder => ("Nuova cartella", "Crea"),
        Action::Rename => ("Rinomina", "Rinomina"),
        Action::Delete(Side::Remote) => ("Elimina dal server?", "Elimina"),
        Action::Delete(Side::Local) => ("Sposta nel Cestino?", "Sposta nel Cestino"),
        Action::Path => ("Vai alla cartella", "Apri"),
    };
    let mut content = column![title(caption, 18)].spacing(14).width(390);
    if action == Action::Folder
        && let Some((_, folder)) = &app.folder
    {
        let source = match folder.side() {
            Side::Local => "Sul computer",
            Side::Remote => &app.tabs[app.active].access.profile.host,
        };
        content = content.push(
            text(format!("{source}  ›  {}", folder.path()))
                .size(13)
                .style(muted),
        );
    }
    if let Action::Delete(side) = action {
        let Some(targets) = &app.removal else {
            return back();
        };
        let count = targets.entries.len();
        let origin = if side == Side::Remote {
            format!("{} · {}", targets.host, targets.folder)
        } else {
            format!("Sul computer · {}", targets.folder)
        };
        let warning = if side == Side::Local {
            "Solo gli elementi locali verranno spostati nel Cestino. Il server non verrà modificato."
        } else if targets.entries.iter().any(|entry| entry.directory) {
            "L’eliminazione sul server è definitiva. Le cartelle non vuote non vengono rimosse."
        } else {
            "L’eliminazione sul server è definitiva. I file locali non verranno modificati."
        };
        let mut names = column![].spacing(4).padding([0, 6]);
        for item in &targets.entries {
            names = names.push(text(&item.name).size(14));
        }
        content = content
            .push(text(origin).size(13).style(muted))
            .push(title(
                if count == 1 {
                    "1 elemento".to_string()
                } else {
                    format!("{count} elementi")
                },
                14,
            ))
            .push(
                container(scrollable(names))
                    .max_height(152)
                    .padding(10)
                    .width(Fill)
                    .style(|theme| rail(theme).border(border::rounded(9))),
            )
            .push(text(warning).size(14));
    } else {
        content = content.push(
            text_input(
                if action == Action::Folder {
                    "Nome cartella"
                } else {
                    ""
                },
                &app.value,
            )
            .id("action")
            .on_input(|s| Message::Edit(Field::Value, s))
            .on_submit(Message::Confirm)
            .padding(8)
            .size(14)
            .style(input_style),
        );
    }
    if let Some(notice) = &app.notice {
        content = content.push(text(notice).size(13).style(|theme: &Theme| text::Style {
            color: Some(theme.palette().danger),
        }));
    }
    let confirm: Ui = if matches!(action, Action::Delete(_)) {
        button(ok)
            .on_press(Message::Confirm)
            .style(|t: &Theme, s| button::Style {
                background: Some(t.palette().danger.into()),
                ..capsule(t, s, true)
            })
            .padding([7, 16])
            .into()
    } else {
        primary(ok, Message::Confirm)
    };
    let card = container(
        content.push(
            row![
                space().width(Fill),
                secondary("Annulla", Message::Back),
                confirm
            ]
            .spacing(8)
            .align_y(Center),
        ),
    )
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
    // The sheet captures every pointer press, including clicks on the dimmed browser.
    let sheet = container(card)
        .center(Fill)
        .style(|_| container::background(Color::BLACK.scale_alpha(0.27)));
    iced::widget::opaque(sheet)
}

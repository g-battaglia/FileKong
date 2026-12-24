//! Preferences and confirmations shown above the window, never instead of it.
use super::*;
use iced::widget::{Row, column, toggler};
use std::fmt;

/// Every settings row has the same height, whatever its control.
const ROW: u32 = 32;

/// Per-file bandwidth in readable units.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Rate(u32);
impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => f.write_str("Nessun limite"),
            n if n < 1024 => write!(f, "{n} KiB/s"),
            n => write!(f, "{} MiB/s", n / 1024),
        }
    }
}

/// A rounded card of rows separated by hairlines, in the style of System Settings.
fn group<'a>(caption: &'static str, rows: Vec<Ui<'a>>) -> Ui<'a> {
    let mut body = column![];
    for (index, item) in rows.into_iter().enumerate() {
        if index > 0 {
            body = body.push(
                container(space().height(1).width(Fill))
                    .style(|theme| container::background(line(theme))),
            );
        }
        body = body.push(container(item).center_y(ROW));
    }
    column![
        container(title(caption, 12).style(muted)).padding([0, 12]),
        container(body)
            .padding([0, 12])
            .width(Fill)
            .style(|theme| container::Style {
                background: Some(tone(theme, color!(0xf1f1f4), color!(0x3b3b3e)).into()),
                border: border::rounded(11),
                ..Default::default()
            })
    ]
    .spacing(6)
    .into()
}

/// One label with its control aligned to the trailing edge.
fn setting<'a>(label: &'static str, control: impl Into<Ui<'a>>) -> Ui<'a> {
    row![text(label).size(13).width(Fill), control.into()]
        .align_y(Center)
        .spacing(12)
        .into()
}

/// The entire row is a hit target for its switch.
fn switch<'a>(label: &'static str, on: bool, key: OptionKey) -> Ui<'a> {
    let control = toggler(on)
        .size(18)
        .on_toggle(move |_| Message::Set(key))
        .style(|theme, status| {
            let mut style = toggler::default(theme, status);
            let on = match status {
                toggler::Status::Active { is_toggled }
                | toggler::Status::Hovered { is_toggled }
                | toggler::Status::Disabled { is_toggled } => is_toggled,
            };
            style.background = if on {
                tone(theme, color!(0x006ce3), color!(0x087cf0))
            } else {
                tone(theme, color!(0xcdcdd3), color!(0x68686d))
            }
            .into();
            style.foreground = Color::WHITE.into();
            style.background_border_width = 0.;
            style.padding_ratio = 0.1;
            style
        });
    // The switch captures its own presses, so a click never toggles twice.
    mouse_area(container(setting(label, control)).center_y(ROW))
        .on_press(Message::Set(key))
        .into()
}

/// Mutually exclusive choices share one well, with the current one raised.
fn segments<'a>(options: impl IntoIterator<Item = (&'static str, bool, OptionKey)>) -> Ui<'a> {
    let choices = options.into_iter().map(|(label, active, key)| {
        button(text(label).size(12.5))
            .padding([3, 11])
            .on_press(Message::Set(key))
            .style(move |theme, status| {
                let mut style = quiet(theme, status);
                if active {
                    style.background = Some(tone(theme, Color::WHITE, color!(0x69696e)).into());
                }
                style.border = border::rounded(6);
                style
            })
            .into()
    });
    container(Row::with_children(choices))
        .padding(2)
        .style(|theme| container::Style {
            background: Some(tone(theme, color!(0xdfdfe4), color!(0x29292b)).into()),
            border: border::rounded(8),
            ..Default::default()
        })
        .into()
}

/// Keeps appearance controls out of the everyday toolbar.
pub(super) fn preferences(app: &App) -> Ui<'_> {
    let s = &app.settings;
    let theme = [
        ("Sistema", Appearance::System),
        ("Chiaro", Appearance::Light),
        ("Scuro", Appearance::Dark),
    ]
    .map(|(label, value)| (label, s.theme == value, OptionKey::Theme(value)));
    let panel = [
        ("Solo server", Panel::Single),
        ("Affianca", Panel::Split),
        ("Dettagli", Panel::Info),
    ]
    .map(|(label, value)| (label, s.panel == value, OptionKey::Panel(value)));
    let mut look = vec![
        setting("Tema", segments(theme)),
        setting("Pannelli", segments(panel)),
    ];
    if s.panel == Panel::Split {
        look.push(setting(
            "Larghezza pannello locale",
            row![
                iced::widget::slider(25..=75, s.split, |v| Message::Set(OptionKey::Split(v)))
                    .width(130),
                text(format!("{}%", s.split))
                    .size(13)
                    .width(34)
                    .align_x(Right)
            ]
            .align_y(Center)
            .spacing(8),
        ));
    }
    look.push(switch(
        "Albero delle cartelle",
        s.sidebar,
        OptionKey::Sidebar,
    ));
    let list = vec![
        switch("Righe compatte", s.compact, OptionKey::Compact),
        switch("Dimensione", s.sizes, OptionKey::Sizes),
        switch("Data di modifica", s.dates, OptionKey::Dates),
        switch("File nascosti", s.hidden, OptionKey::Hidden),
    ];
    let transfers = vec![
        switch("Mostra tutta la coda", s.queue, OptionKey::Queue),
        setting(
            "Trasferimenti simultanei per server",
            pick_list([1, 2, 3, 4, 5, 6, 7, 8], Some(s.parallel), |v| {
                Message::Set(OptionKey::Parallel(v))
            })
            .padding([3, 9])
            .style(popup)
            .text_size(13),
        ),
        setting(
            "Velocità massima per file",
            pick_list(
                [0, 128, 512, 1024, 4096, 8192, 16384].map(Rate),
                Some(Rate(s.bandwidth)),
                |v| Message::Set(OptionKey::Limit(v.0)),
            )
            .padding([3, 9])
            .style(popup)
            .text_size(13),
        ),
    ];
    let groups = column![
        group("Aspetto", look),
        group("Elenco dei file", list),
        group("Trasferimenti", transfers)
    ]
    .spacing(14);
    // Reserve the title, the footer and the window margin. Only short windows scroll,
    // and only then does the scrollbar need a gutter.
    let gutter = if app.size.height < 624. { 12 } else { 0 };
    let groups = container(groups).padding(iced::Padding::ZERO.right(gutter));
    let content = container(scroller(groups)).max_height((app.size.height - 160.).max(180.));
    let actions = row![
        secondary("Ripristina", Message::Set(OptionKey::Reset)),
        space().width(Fill),
        primary("Fine", Message::Back)
    ];
    sheet(app, "Vista", 480, content, actions)
}

/// Quitting keeps unfinished work recoverable, but never restarts it silently.
pub(super) fn closing(app: &App) -> Ui<'_> {
    let description = text(
        "Puoi attendere o salvare la coda. I trasferimenti interrotti dovranno essere riavviati manualmente.",
    )
    .size(14);
    let actions = row![
        space().width(Fill),
        secondary("Continua a trasferire", Message::Back),
        primary("Salva la coda ed esci", Message::Exit)
    ]
    .spacing(8);
    sheet(app, "Trasferimenti in corso", 440, description, actions)
}

/// Destructive commands name the target and require a second action.
pub(super) fn action(app: &App, action: Action) -> Ui<'_> {
    let (caption, ok) = match action {
        Action::Folder => ("Nuova cartella", "Crea"),
        Action::Rename => ("Rinomina", "Rinomina"),
        Action::Delete(Side::Remote) => ("Elimina dal server?", "Elimina"),
        Action::Delete(Side::Local) => ("Sposta nel Cestino?", "Sposta nel Cestino"),
        Action::Path => ("Vai alla cartella", "Apri"),
    };
    let mut content = column![].spacing(14);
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
                container(scroller(names))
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
    let confirm: Ui = if matches!(action, Action::Delete(_)) {
        button(title(ok, 13))
            .on_press(Message::Confirm)
            .style(|t: &Theme, s| button::Style {
                background: Some(tone(t, color!(0xd0342c), color!(0xd8453d)).into()),
                ..capsule(t, s, true)
            })
            .padding([6, 14])
            .into()
    } else {
        primary(ok, Message::Confirm)
    };
    let actions = row![
        space().width(Fill),
        secondary("Annulla", Message::Back),
        confirm
    ]
    .spacing(8);
    sheet(app, caption, 434, content, actions)
}

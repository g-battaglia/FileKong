//! A source list and a compact Mac-style connection sheet.
use super::*;
use crate::storage::Group;
use iced::widget::{column, text::Wrapping};

/// Small original outline symbols, independent of platform font coverage.
fn symbol<'a>(path: &str, selected: bool) -> Ui<'a> {
    let source = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{path}" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    svg(svg::Handle::from_memory(source.into_bytes()))
        .width(18)
        .height(18)
        .style(move |theme: &Theme, _| svg::Style {
            color: Some(if selected {
                Color::WHITE
            } else {
                theme.palette().primary
            }),
        })
        .into()
}
/// Compact source list selection, with a wide rounded hit area.
fn source<'a>(content: Ui<'a>, active: bool, message: Message) -> Ui<'a> {
    button(content)
        .width(Fill)
        .padding([8, 10])
        .style(move |theme, status| {
            if !active {
                return quiet(theme, status);
            }
            button::Style {
                background: Some(tone(theme, color!(0x006ce3), color!(0x0874df)).into()),
                text_color: Color::WHITE,
                border: border::rounded(11),
                ..Default::default()
            }
        })
        .on_press(message)
        .into()
}
/// Headings are aligned with the label inset rather than the selection edge.
fn section<'a>(label: &str) -> Ui<'a> {
    container(title(label, 12).style(muted))
        .padding(iced::Padding::from([4, 10]).top(14))
        .into()
}
/// Shows each profile once, grouped by pinned, last use and older saved connections.
pub(super) fn sidebar(app: &App, home: bool) -> Ui<'_> {
    let selected = if home {
        app.form.selected.clone()
    } else {
        app.tabs.get(app.active).map(|t| t.access.profile.id())
    };
    let new = selected.is_none();
    let plus = symbol(
        "M12 7v10M7 12h10M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0",
        new,
    );
    let new_row = row![plus, title("Nuova connessione", 13)]
        .spacing(8)
        .align_y(Center);
    let mut rows = column![source(new_row.into(), new, Message::Form(None))].spacing(3);
    let mut recent = false;
    for (group, label) in [
        (Group::Pinned, "Preferiti"),
        (Group::Recent, "Recenti"),
        (Group::Saved, "Altri server"),
    ] {
        let mut heading = true;
        for (index, profile) in app
            .library
            .profiles
            .iter()
            .enumerate()
            .filter(|(_, p)| app.library.group(p) == group)
        {
            if heading {
                rows = rows.push(section(label));
                heading = false;
            }
            recent |= group == Group::Recent;
            let active = selected.as_deref() == Some(profile.id().as_str());
            let icon = match group {
                Group::Pinned => "m12 2 3 6.4 7 .9-5.1 5 .9 7-5.8-3.4-5.8 3.4.9-7-5.1-5 7-.9Z",
                Group::Recent => "M4 6a10 10 0 1 1-1 11M4 2v5h5M12 7v5l4 2",
                Group::Saved => "M4 3h16v7H4zM4 14h16v7H4zM7 6.5h1M7 17.5h1",
            };
            let description = if profile.user.is_empty() {
                profile.protocol.to_string()
            } else {
                format!("{} · {}", profile.protocol, profile.user)
            };
            let label = column![
                title(&profile.host, 13).wrapping(Wrapping::None),
                text(description)
                    .size(11.5)
                    .wrapping(Wrapping::None)
                    .style(move |theme| if active {
                        text::Style {
                            color: Some(Color::WHITE.scale_alpha(0.85)),
                        }
                    } else {
                        muted(theme)
                    })
            ]
            .spacing(2);
            let line = row![
                symbol(icon, active),
                container(label).clip(true).width(Fill)
            ]
            .spacing(9)
            .align_y(Center);
            rows = rows.push(source(line.into(), active, Message::Form(Some(index))));
        }
    }
    if app.library.profiles.is_empty() {
        rows = rows.push(section("Recenti")).push(
            container(
                text("Qui ritroverai i server dopo la prima connessione.")
                    .size(12)
                    .style(muted),
            )
            .padding([2, 10]),
        );
    }
    if !app.library.bookmarks.is_empty() {
        rows = rows.push(section("Cartelle"));
    }
    for (i, b) in app.library.bookmarks.iter().enumerate() {
        let host = app
            .library
            .profiles
            .iter()
            .find(|p| p.id() == b.server)
            .map(|p| p.host.as_str())
            .unwrap_or_default();
        rows = rows.push(tool(
            format!("{host}  {}", b.path.as_str()),
            Message::Favorite(i),
        ));
    }
    let mut body = column![];
    if home {
        body = body.push(drag_area(space()));
    } else {
        body = body.push(space().height(10));
    }
    body = body.push(scrollable(rows).height(Fill));
    if recent {
        body = body.push(tool("Cancella recenti", Message::ClearHistory));
    }
    // The native macOS window controls sit above the first 44 points. Let
    // AppKit clip the outer corners; an inset outline would cross the buttons.
    let sidebar = container(body.spacing(6))
        .padding(iced::Padding::from([0, 12]).bottom(12))
        .width(Fill)
        .height(Fill)
        .style(rail);
    row![sidebar, rule::vertical(1)]
        .width(SIDEBAR)
        .height(Fill)
        .into()
}
/// Balanced groups, with one hairline border around the group instead of each label.
fn group<'a>(body: impl Into<Ui<'a>>) -> Ui<'a> {
    container(body)
        .width(Fill)
        .padding([13, 15])
        .style(|theme| container::Style {
            border: border::rounded(16).width(0.8).color(line(theme)),
            background: Some(tone(theme, color!(0xf6f6f8), color!(0x303033)).into()),
            ..Default::default()
        })
        .into()
}
/// Aligns field labels across every protocol, including advanced settings.
fn labeled<'a>(label: &'static str, control: impl Into<Ui<'a>>) -> Ui<'a> {
    row![
        text(label).size(13).width(100),
        container(control).width(Fill)
    ]
    .align_y(Center)
    .spacing(8)
    .into()
}
/// Border, focus ring and height are shared by all editable settings.
fn input<'a>(kind: Field, value: &'a str, hint: &'static str) -> Ui<'a> {
    let mut widget = text_input(hint, value)
        .size(13.5)
        .padding([6, 9])
        .style(input_style)
        .secure(matches!(kind, Field::Secret))
        .on_input(move |v| Message::Edit(kind, v))
        .on_submit(Message::Connect);
    if matches!(kind, Field::Address) {
        widget = widget.id("address");
    }
    widget.into()
}
/// A dedicated SSH verification sheet prevents accidental acceptance with Return.
fn trust<'a>(form: &'a Form, pin: &'a str) -> Ui<'a> {
    let label = format!("{}:{}", form.profile.host, form.profile.port);
    let info = column![
        title("Impronta della chiave SSH", 13),
        text(pin).size(12.5).font(iced::Font::MONOSPACE),
        tool("Copia impronta", Message::CopyPin)
    ]
    .spacing(10);
    column![logo(48),title("Verifica il server SSH",21),text(label).size(14).style(muted),text("È la prima connessione a questo server. Confronta l’impronta con quella fornita dall’amministratore prima di continuare.").size(14),group(info),row![space().width(Fill),secondary("Annulla",Message::Reject),primary("Conferma e connetti",Message::Trust)].spacing(8)].spacing(15).align_x(Center).width(Fill).into()
}
/// The primary connection editor. Only the protocol-specific controls change.
fn editor(app: &App) -> Ui<'_> {
    let f = &app.form;
    let p = &f.profile;
    let s3 = p.protocol == Protocol::S3;
    let ssh = p.protocol == Protocol::Sftp;
    if let Some(pin) = &f.pin {
        return trust(f, pin);
    }
    let saved = f
        .selected
        .as_ref()
        .and_then(|id| app.library.profiles.iter().find(|p| p.id() == *id));
    let mut form = column![
        logo(52),
        title(saved.map_or("Nuova connessione", |p| p.host.as_str()), 21)
    ]
    .align_x(Center)
    .spacing(12);
    if let Some(when) = saved.and_then(|profile| app.library.last_connection(profile)) {
        form = form.push(
            text(format!("Ultima connessione: {when}"))
                .size(12)
                .style(muted),
        );
    }
    let protocols = [
        Protocol::Explicit,
        Protocol::Implicit,
        Protocol::Ftp,
        Protocol::Sftp,
        Protocol::Davs,
        Protocol::Dav,
        Protocol::S3,
    ];
    let protocol = pick_list(protocols, Some(p.protocol), Message::Protocol)
        .width(Fill)
        .text_size(13.5)
        .padding([6, 9])
        .style(popup);
    let server = row![
        container(input(Field::Address, &f.address, "Indirizzo o URL")).width(Fill),
        text("Porta").size(13),
        container(input(Field::Port, &f.port, "21")).width(66)
    ]
    .spacing(8)
    .align_y(Center);
    let mut fields = column![
        labeled("Protocollo", protocol),
        labeled("Server", server),
        labeled(
            if s3 { "ID chiave" } else { "Utente" },
            input(
                Field::User,
                &p.user,
                if matches!(
                    p.protocol,
                    Protocol::Ftp | Protocol::Explicit | Protocol::Implicit
                ) {
                    "Facoltativo per accesso anonimo"
                } else {
                    "Nome utente"
                }
            )
        )
    ]
    .spacing(10);
    if s3 {
        fields = fields
            .push(labeled(
                "Bucket",
                input(Field::Bucket, &p.bucket, "Nome bucket"),
            ))
            .push(labeled(
                "Regione",
                input(Field::Region, &p.region, "us-east-1"),
            ));
    }
    let password = input(
        Field::Secret,
        &f.secret,
        if ssh && p.key.is_none() {
            "Vuoto per usare l’agente SSH"
        } else {
            ""
        },
    );
    fields = fields.push(labeled(
        if ssh && p.key.is_some() {
            "Passphrase"
        } else if s3 {
            "Chiave segreta"
        } else {
            "Password"
        },
        password,
    ));
    let remember = checkbox(f.remember)
        .size(15)
        .spacing(7)
        .label("Salva nel portachiavi")
        .text_size(13)
        .style(check)
        .on_toggle(Message::Remember);
    fields = fields.push(labeled("", remember));
    form = form.push(group(fields));
    if f.advanced {
        let mut extra = column![labeled(
            "Cartella iniziale",
            input(Field::Path, &f.path, "/")
        )]
        .spacing(10);
        if matches!(
            p.protocol,
            Protocol::Explicit | Protocol::Implicit | Protocol::Ftp
        ) {
            extra = extra.push(labeled(
                "",
                checkbox(p.active)
                    .label("FTP attivo")
                    .size(15)
                    .style(check)
                    .text_size(13)
                    .on_toggle(Message::Active),
            ));
        }
        if !p.protocol.insecure() {
            let file = if ssh { &p.key } else { &p.ca };
            let caption = file
                .as_deref()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Scegli file…".to_string());
            extra = extra.push(labeled(
                if ssh { "Chiave SSH" } else { "CA privata" },
                tool(caption, Message::PickKey),
            ));
        }
        form = form.push(group(extra));
    }
    if p.protocol.insecure() {
        form = form.push(
            checkbox(f.insecure)
                .size(15)
                .style(check)
                .label("Accetto di inviare dati e password in chiaro")
                .text_size(13)
                .on_toggle(Message::Insecure),
        );
    }
    let advanced = tool(
        if f.advanced {
            "Nascondi opzioni"
        } else {
            "Avanzate…"
        },
        Message::Advanced,
    );
    let submit = if f.busy || app.loading {
        container(
            text(if f.busy {
                "Connessione…"
            } else {
                "Apertura…"
            })
            .size(13)
            .style(muted),
        )
        .padding(7)
        .into()
    } else {
        primary("Connetti", Message::Connect)
    };
    form.push(row![advanced, space().width(Fill), submit].align_y(Center))
        .into()
}
/// The sidebar owns the traffic-light inset. Content stays centered as a Mac window grows.
pub(super) fn page(app: &App) -> Ui<'_> {
    let mut header = row![drag_area(title("FileKong", 14))]
        .spacing(6)
        .align_y(Center);
    if !app.tabs.is_empty() {
        header = header.push(back());
    }
    if !app.form.address.is_empty() && app.form.pin.is_none() && !app.form.busy {
        let pinned = app.form.selected.as_ref().is_some_and(|id| {
            app.library
                .profiles
                .iter()
                .any(|p| p.id() == *id && app.library.group(p) == Group::Pinned)
        });
        header = header.push(secondary(
            if pinned {
                "Rimuovi dai preferiti"
            } else {
                "Aggiungi ai preferiti"
            },
            Message::PinServer,
        ));
    }
    header = header.push(tool("Vista", Message::Preferences));
    let inset = if app.size.height > 595. && !app.form.advanced {
        42
    } else {
        10
    };
    let panel = container(editor(app)).max_width(460);
    let body = scrollable(container(panel).center_x(Fill).padding([inset, 20]))
        .width(Fill)
        .height(Fill);
    let right = column![
        container(header).padding(iced::Padding::from([0, 16]).top(4)),
        body
    ]
    .width(Fill);
    row![sidebar(app, true), right].height(Fill).into()
}

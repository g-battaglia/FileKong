//! Presentation and Italian copy. All actions are typed messages.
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

mod files;
mod tools;

/// A native widget tree, never web content.
type Ui<'a> = Element<'a, Message>;
/// Original app mark; Iced caches the SVG by its contents.
fn logo<'a>(size: u32) -> Ui<'a> {
    svg(svg::Handle::from_memory(
        &include_bytes!("../assets/kong.svg")[..],
    ))
    .width(size)
    .height(size)
    .into()
}
/// Consistent typographic hierarchy without a bundled font.
fn title<'a>(label: impl Into<String>, size: u32) -> iced::widget::Text<'a> {
    text(label.into()).size(size).font(iced::Font {
        weight: iced::font::Weight::Semibold,
        ..iced::Font::DEFAULT
    })
}
/// A restrained, readable secondary color on both surfaces.
fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(if theme.extended_palette().is_dark {
            color!(0xafbcd1)
        } else {
            color!(0x57677f)
        }),
    }
}
/// Low contrast backgrounds separate tools from the file table.
fn rail(theme: &Theme) -> container::Style {
    container::background(if theme.extended_palette().is_dark {
        color!(0x1e2330)
    } else {
        color!(0xf2f5fa)
    })
}
/// Keep toolbar commands quiet until the pointer is over the action.
fn quiet(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = button::text(theme, status);
    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        style.background = Some(theme.extended_palette().background.weak.color.into());
        style.border = border::rounded(7);
    }
    style
}
/// Native keyboard focus and hover feedback for secondary commands.
fn tool<'a>(label: impl Into<String>, action: Message) -> Ui<'a> {
    button(text(label.into()).size(14))
        .padding([7, 10])
        .style(quiet)
        .on_press(action)
        .into()
}
/// Indigo is reserved for the main action in each context.
fn primary(label: &'static str, action: Message) -> Ui<'static> {
    button(title(label, 14))
        .padding([9, 16])
        .on_press(action)
        .style(|_, status| button::Style {
            background: Some(
                if status == button::Status::Hovered {
                    color!(0x373ea8)
                } else {
                    color!(0x484fc6)
                }
                .into(),
            ),
            text_color: Color::WHITE,
            border: border::rounded(8),
            ..Default::default()
        })
        .into()
}
/// Controls for mutually exclusive presentation choices.
fn choice(label: &'static str, active: bool, setting: OptionKey) -> Ui<'static> {
    button(text(label).size(14))
        .padding([7, 12])
        .style(if active {
            button::primary
        } else {
            button::subtle
        })
        .on_press(Message::Set(setting))
        .into()
}
/// Right-aligned return or cancellation action.
fn back() -> Ui<'static> {
    tool("Indietro", Message::Back)
}
/// Draws the shared frame and routes to the active page.
pub(super) fn window(app: &App) -> Ui<'_> {
    let body: Ui = match app.page {
        Page::Connect => connect(app),
        Page::Files => files::browser(app),
        Page::View => preferences(app),
        Page::Action(action) => dialog(app, action),
        Page::Tools => tools::page(app),
        Page::Closing => {
            let description = "Puoi attendere o salvare la coda. I trasferimenti interrotti dovranno essere riavviati manualmente.";
            let buttons = row![back(), primary("Salva la coda ed esci", Message::Exit)].spacing(8);
            container(
                column![
                    title("Trasferimenti in corso", 22),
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
    if let Some(notice) = &app.notice {
        frame = frame.push(
            container(
                row![
                    text(notice).size(14).width(Fill),
                    tool("Chiudi", Message::Dismiss)
                ]
                .align_y(Center),
            )
            .padding([7, 16])
            .style(rail),
        );
    }
    frame = frame.push(container(body).width(Fill).height(Fill));
    if app.page == Page::Files && !app.jobs.is_empty() {
        frame = frame.push(files::queue(app));
    }
    frame.into()
}

/// Labeled form fields with a shared input rhythm and explicit secret handling.
fn field<'a>(label: &'static str, hint: &'static str, value: &'a str, kind: Field) -> Ui<'a> {
    let mut input = text_input(hint, value)
        .padding(10)
        .size(15)
        .style(|theme, status| {
            let mut style = text_input::default(theme, status);
            style.border.radius = 7.0.into();
            style
        })
        .on_input(move |value| Message::Edit(kind, value))
        .on_submit(Message::Connect);
    if matches!(kind, Field::Address) {
        input = input.id("address");
    }
    if matches!(kind, Field::Secret) {
        input = input.secure(true);
    }
    column![text(label).size(13).style(muted), input]
        .spacing(6)
        .into()
}
/// Progressive disclosure: simple login up front, protocol-specific options behind one button.
fn connect(app: &App) -> Ui<'_> {
    let f = &app.form;
    let p = &f.profile;
    let s3 = p.protocol == Protocol::S3;
    let mut head = row![logo(31), title("FileKong", 20), space().width(Fill)]
        .spacing(10)
        .align_y(Center);
    if !app.tabs.is_empty() {
        head = head.push(back());
    }
    head = head.push(tool("Vista", Message::Preferences));
    let mut form = column![title("Nuova connessione", 25)]
        .spacing(15)
        .width(420);
    let protocols = [
        Protocol::Explicit,
        Protocol::Implicit,
        Protocol::Ftp,
        Protocol::Sftp,
        Protocol::Davs,
        Protocol::Dav,
        Protocol::S3,
    ];
    form = form.push(
        column![
            text("Protocollo").size(13).style(muted),
            pick_list(protocols, Some(p.protocol), Message::Protocol)
                .width(Fill)
                .padding(10)
                .text_size(15)
        ]
        .spacing(6),
    );
    form = form.push(
        row![
            container(field(
                "Server",
                "Indirizzo o URL del server",
                &f.address,
                Field::Address
            ))
            .width(Fill),
            container(field("Porta", "21", &f.port, Field::Port)).width(88)
        ]
        .spacing(12),
    );
    form = form.push(field(
        if s3 { "ID chiave di accesso" } else { "Utente" },
        if matches!(
            p.protocol,
            Protocol::Explicit | Protocol::Implicit | Protocol::Ftp
        ) {
            "Vuoto per accesso anonimo"
        } else {
            "Nome utente"
        },
        &p.user,
        Field::User,
    ));
    if s3 {
        form = form.push(
            row![
                field("Bucket", "Nome bucket", &p.bucket, Field::Bucket),
                field("Regione", "us-east-1", &p.region, Field::Region)
            ]
            .spacing(12),
        );
    }
    form = form.push(field(
        if p.protocol == Protocol::Sftp && p.key.is_some() {
            "Passphrase"
        } else if s3 {
            "Chiave segreta"
        } else {
            "Password"
        },
        if p.protocol == Protocol::Sftp && p.key.is_none() {
            "Vuoto per usare l’agente SSH"
        } else {
            ""
        },
        &f.secret,
        Field::Secret,
    ));
    form = form.push(
        row![
            checkbox(f.remember)
                .label("Salva nel portachiavi")
                .text_size(14)
                .on_toggle(Message::Remember),
            space().width(Fill),
            tool(
                if f.advanced {
                    "Meno opzioni"
                } else {
                    "Avanzate…"
                },
                Message::Advanced
            )
        ]
        .align_y(Center),
    );
    if f.advanced {
        form = form.push(field("Cartella iniziale", "/", &f.path, Field::Path));
        if matches!(
            p.protocol,
            Protocol::Explicit | Protocol::Implicit | Protocol::Ftp
        ) {
            form = form.push(
                checkbox(p.active)
                    .label("FTP attivo")
                    .on_toggle(Message::Active),
            );
        }
        if matches!(
            p.protocol,
            Protocol::Explicit
                | Protocol::Implicit
                | Protocol::Sftp
                | Protocol::Davs
                | Protocol::S3
        ) {
            let ssh = p.protocol == Protocol::Sftp;
            let file = if ssh { &p.key } else { &p.ca };
            form = form.push(
                row![
                    tool(
                        if ssh {
                            "Scegli chiave SSH…"
                        } else {
                            "Aggiungi CA privata…"
                        },
                        Message::PickKey
                    ),
                    text(
                        file.as_deref()
                            .and_then(Path::file_name)
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    )
                    .size(13)
                ]
                .align_y(Center),
            );
        }
    }
    if p.protocol.insecure() {
        form = form.push(
            checkbox(f.insecure)
                .label("Accetto di inviare dati e password in chiaro")
                .text_size(14)
                .on_toggle(Message::Insecure),
        );
    }
    if let Some(pin) = &f.pin {
        form=form.push(text("Server SSH sconosciuto. Verifica questa impronta con chi lo gestisce prima di continuare.").size(14)).push(text(pin).size(13)).push(primary("Conferma impronta e connetti",Message::Trust));
    } else if f.busy || app.loading {
        form = form.push(
            text(if f.busy {
                "Connessione in corso…"
            } else {
                "Apertura archivio…"
            })
            .style(muted),
        );
    } else {
        form = form.push(row![
            space().width(Fill),
            primary("Connetti", Message::Connect)
        ]);
    }
    let mut layout = row![];
    if !app.library.profiles.is_empty() {
        layout = layout.push(files::sidebar(app));
    }
    layout = layout.push(
        scrollable(container(form).center_x(Fill).padding([34, 20]))
            .height(Fill)
            .width(Fill),
    );
    column![
        container(head).padding([14, 22]),
        rule::horizontal(1),
        layout.height(Fill)
    ]
    .into()
}

/// Keeps appearance controls out of the everyday toolbar.
fn preferences(app: &App) -> Ui<'_> {
    let s = &app.settings;
    let mut options = column![
        row![
            title("Vista e trasferimenti", 23),
            space().width(Fill),
            back()
        ]
        .align_y(Center),
        title("Tema", 15),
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
        title("Spazio di lavoro", 15),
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
    .spacing(15)
    .width(480);
    if s.panel == Panel::Split {
        options = options.push(
            row![
                text("Pannello locale").size(14),
                iced::widget::slider(25..=75, s.split, |v| Message::Set(OptionKey::Split(v))),
                text(format!("{}%", s.split)).size(14)
            ]
            .spacing(12),
        );
    }
    for (label, value, key) in [
        ("Server e preferiti", s.sidebar, OptionKey::Sidebar),
        ("Righe compatte", s.compact, OptionKey::Compact),
        ("Mostra file nascosti", s.hidden, OptionKey::Hidden),
        ("Colonna dimensione", s.sizes, OptionKey::Sizes),
        ("Colonna modifica", s.dates, OptionKey::Dates),
        ("Espandi trasferimenti", s.queue, OptionKey::Queue),
    ] {
        options = options.push(
            checkbox(value)
                .label(label)
                .text_size(15)
                .on_toggle(move |_| Message::Set(key)),
        );
    }
    options = options.push(rule::horizontal(1)).push(
        row![
            text("Trasferimenti simultanei per server").width(Fill),
            pick_list(
                [1, 2, 3, 4, 5, 6, 7, 8],
                Some(s.parallel),
                |v| Message::Set(OptionKey::Parallel(v))
            )
        ]
        .align_y(Center),
    );
    options = options.push(
        row![
            text("KiB/s per file (0 = illimitati)").width(Fill),
            pick_list(
                [0, 128, 512, 1024, 4096, 8192, 16384],
                Some(s.bandwidth),
                |v| Message::Set(OptionKey::Limit(v))
            )
        ]
        .align_y(Center),
    );
    options = options.push(row![
        tool("Ripristina vista", Message::Set(OptionKey::Reset)),
        space().width(Fill),
        primary("Fine", Message::Back)
    ]);
    scrollable(container(options).center_x(Fill).padding(30)).into()
}

/// Destructive commands always name the target and require a second action.
fn dialog(app: &App, action: Action) -> Ui<'_> {
    let (caption, ok) = match action {
        Action::Folder => ("Nuova cartella", "Crea"),
        Action::Rename => ("Rinomina", "Rinomina"),
        Action::Delete => ("Elimina dal server?", "Elimina"),
        Action::Path => ("Vai alla cartella", "Apri"),
    };
    let mut content = column![title(caption, 22)].spacing(18).width(440);
    if action == Action::Delete {
        if let Some(entry) = app.pane(Side::Remote).and_then(Pane::one) {
            content = content.push(text(format!(
                "«{}» verrà rimosso dal server. Questa operazione non può essere annullata.",
                entry.name
            )));
        }
    } else {
        content = content.push(
            text_input("", &app.value)
                .id("action")
                .on_input(|s| Message::Edit(Field::Value, s))
                .on_submit(Message::Confirm)
                .padding(10),
        );
    }
    let confirm: Ui = if action == Action::Delete {
        button(ok)
            .on_press(Message::Confirm)
            .style(button::danger)
            .padding(10)
            .into()
    } else {
        primary(ok, Message::Confirm)
    };
    container(content.push(row![back(), space().width(Fill), confirm].align_y(Center)))
        .center(Fill)
        .into()
}

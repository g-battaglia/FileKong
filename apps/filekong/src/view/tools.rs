//! Recursive search, bounded previews and an explicit copy plan, each in its own sheet.
use super::*;
use iced::widget::{Column, column, image, text::Wrapping};
use update::tools::{Inspect, Report};

/// The scrolling part adapts to its contents, then stops before the window edge.
fn results<'a>(app: &App, rows: Column<'a, Message>) -> Ui<'a> {
    container(scroller(rows.width(Fill)))
        .width(Fill)
        .padding(8)
        .max_height((app.size.height - 290.).clamp(120., 460.))
        .style(|theme| container::Style {
            background: Some(tone(theme, color!(0xf1f1f4), color!(0x29292b)).into()),
            border: border::rounded(10),
            ..Default::default()
        })
        .into()
}

/// Progress and empty states share the position of the results they stand in for.
fn note<'a>(label: impl Into<String>) -> Ui<'a> {
    text(label.into()).size(13).style(muted).into()
}

/// One folder of the comparison, with the side spelled out rather than implied.
fn endpoint<'a>(label: &'static str, path: &'a str) -> Ui<'a> {
    row![
        text(label).size(13).style(muted).width(76),
        text(path).size(13).width(Fill)
    ]
    .into()
}

/// Matches lead with the file name; the folder that will open is below it.
fn found<'a>(paths: &'a [RemotePath]) -> Column<'a, Message> {
    let mut rows = column![];
    for path in paths {
        let folder = path.parent().as_str().to_owned();
        let label = column![
            text(path.name()).size(13).wrapping(Wrapping::None),
            text(folder.clone())
                .size(11.5)
                .style(muted)
                .wrapping(Wrapping::None)
        ]
        .spacing(1);
        rows = rows.push(
            button(container(label).clip(true).width(Fill))
                .width(Fill)
                .padding([5, 8])
                .style(quiet)
                .on_press(Message::Navigate(Side::Remote, Navigation::Open, folder)),
        );
    }
    rows
}

/// Query field first, so results can be refined without reopening the sheet.
fn search(app: &App) -> Ui<'_> {
    let busy = app.tools.task.is_some();
    let start = Message::Inspect(Inspect::Search);
    let mut content = column![
        note(format!("In {}", app.tabs[app.active].pane.path)),
        row![
            text_input("Parte del nome", &app.value)
                .id("recursive-search")
                .on_input(|s| Message::Edit(Field::Value, s))
                .on_submit(start.clone())
                .padding(8)
                .size(14)
                .style(input_style),
            command(
                "Cerca",
                (!busy && !app.value.trim().is_empty()).then_some(start),
                true
            )
        ]
        .align_y(Center)
        .spacing(8)
    ]
    .spacing(12);
    match app.tools.report.as_deref() {
        None if busy => content = content.push(note("Ricerca in corso…")),
        Some(Report::Found(paths)) if paths.is_empty() => {
            content = content.push(note("Nessun risultato"));
        }
        Some(Report::Found(paths)) => {
            let count = match paths.len() {
                1 => "1 risultato".into(),
                200 => "Primi 200 risultati. Restringi la ricerca per vederne altri.".into(),
                n => format!("{n} risultati"),
            };
            content = content
                .push(results(app, found(paths)))
                .push(note(format!("{count} · Fai clic per aprire la cartella")));
        }
        Some(Report::Failed(error)) => content = content.push(failure(error)),
        _ => {}
    }
    sheet(
        app,
        "Cerca nelle sottocartelle",
        520,
        content,
        footer(busy, None),
    )
}

/// Inspection errors remain distinguishable from the text of a previewed file.
fn failure(error: &str) -> Ui<'_> {
    text(error).size(13).style(text::danger).into()
}

/// Closing always cancels the pending request; the label says which of the two happens.
fn footer<'a>(busy: bool, action: Option<Ui<'a>>) -> Ui<'a> {
    let close = if busy { "Annulla" } else { "Chiudi" };
    row![space().width(Fill), secondary(close, Message::Back)]
        .push(action)
        .spacing(8)
        .into()
}

/// Both folders are named before reading, and every copy before it is queued.
fn comparison(app: &App) -> Ui<'_> {
    let busy = app.tools.task.is_some();
    let ready = app.settings.panel == Panel::Split && !app.local.path.is_empty();
    if !ready {
        let content = text("Apri il pannello del computer, scegli la cartella locale, poi seleziona di nuovo «Confronta cartelle…».").size(14);
        let open = primary(
            "Affianca il computer",
            Message::Set(OptionKey::Panel(Panel::Split)),
        );
        return sheet(
            app,
            "Confronta cartelle",
            460,
            content,
            footer(false, Some(open)),
        );
    }
    let mut content = column![
        column![
            endpoint("Computer", &app.local.path),
            endpoint("Server", &app.tabs[app.active].pane.path)
        ]
        .spacing(4)
    ]
    .spacing(12);
    let mut action = None;
    match app.tools.report.as_deref() {
        None if busy => content = content.push(note("Confronto in corso…")),
        Some(Report::Failed(error)) => content = content.push(failure(error)),
        Some(Report::Plan(jobs, conflicts)) if jobs.is_empty() && conflicts.is_empty() => {
            content = content.push(note("Le due cartelle contengono gli stessi elementi."));
        }
        Some(Report::Plan(jobs, conflicts)) => {
            let mut rows = column![].spacing(5).padding([2, 6]);
            for job in jobs {
                let (arrow, target) = if job.direction == Direction::Upload {
                    ("↑", job.remote.as_str().to_owned())
                } else {
                    ("↓", job.local.display().to_string())
                };
                rows = rows.push(text(format!("{arrow}  {target}")).size(13));
            }
            for name in conflicts {
                rows = rows.push(note(format!("Da verificare · {name}")));
            }
            content = content.push(results(app, rows)).push(note(format!(
                "{} da copiare, {} da verificare. Nulla viene eliminato o sostituito.",
                jobs.len(),
                conflicts.len()
            )));
            // A direction is offered only if the plan contains copies both ways.
            let has = |direction| jobs.iter().any(|job| job.direction == direction);
            let mut buttons = row![].spacing(8);
            if has(Direction::Upload) && has(Direction::Download) {
                buttons = buttons
                    .push(secondary(
                        "Solo carica",
                        Message::Apply(Some(Direction::Upload)),
                    ))
                    .push(secondary(
                        "Solo scarica",
                        Message::Apply(Some(Direction::Download)),
                    ));
            }
            if !jobs.is_empty() {
                action = Some(
                    buttons
                        .push(primary("Copia mancanti", Message::Apply(None)))
                        .into(),
                );
            }
        }
        _ => {
            content = content.push(note(
                "Include sottocartelle e file nascosti. Prima di copiare vedrai l’elenco delle differenze.",
            ));
            action = Some(primary(
                "Mostra differenze",
                Message::Inspect(Inspect::Compare),
            ));
        }
    }
    sheet(
        app,
        "Confronta cartelle",
        560,
        content,
        footer(busy, action),
    )
}

/// The file stays the subject: its name is the title, its contents fill the sheet.
fn preview(app: &App) -> Ui<'_> {
    let name = app.tabs[app.active]
        .pane
        .one()
        .map_or("Anteprima", |entry| entry.name.as_str());
    let content: Ui = match app.tools.report.as_deref() {
        Some(Report::Image(handle)) => container(
            image(handle.clone())
                .width(Fill)
                .content_fit(iced::ContentFit::Contain),
        )
        .max_height((app.size.height - 190.).max(160.))
        .center_x(Fill)
        .into(),
        Some(Report::Text(value)) => results(
            app,
            column![text(value).size(12.5).font(iced::Font::MONOSPACE)].padding([2, 6]),
        ),
        Some(Report::Failed(error)) => failure(error),
        _ => note("Lettura in corso…"),
    };
    sheet(
        app,
        name,
        620,
        content,
        footer(app.tools.task.is_some(), None),
    )
}

/// One task per sheet, above the folder it refers to.
pub(super) fn sheet_for(app: &App, kind: Inspect) -> Ui<'_> {
    match kind {
        Inspect::Search => search(app),
        Inspect::Compare => comparison(app),
        Inspect::Preview => preview(app),
    }
}

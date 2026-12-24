//! Context actions, bounded previews and an explicit copy plan.
use super::*;
use iced::widget::{column, image};
use update::tools::{Inspect, Report};

/// Only offers commands relevant to the current resource and view mode.
pub(super) fn page(app: &App) -> Ui<'_> {
    let Some(pane) = app.pane(Side::Remote) else {
        return back();
    };
    let mut content = column![].spacing(12).width(Fill);
    let caption = match app.tools.report.as_deref() {
        None if app.tools.task.is_some() => {
            content = content.push(text("Lettura in corso…"));
            "Operazione in corso"
        }
        None => {
            if let Some(entry) = pane.one() {
                content = content.push(title(&entry.name, 17));
                let mut actions = row![
                    tool("Copia percorso", Message::Clipboard(Side::Remote)),
                    tool("Rinomina", Message::Action(Action::Rename)),
                    tool("Elimina", Message::Action(Action::Delete(Side::Remote)))
                ]
                .spacing(6);
                if !entry.directory && !entry.link {
                    actions = actions.push(tool("Anteprima", Message::Inspect(Inspect::Preview)));
                }
                content = content.push(actions).push(rule::horizontal(1));
            }
            content = content
                .push(title("Cerca nelle sottocartelle", 16))
                .push(
                    row![
                        text_input("Parte del nome", &app.value)
                            .on_input(|s| Message::Edit(Field::Value, s))
                            .on_submit(Message::Inspect(Inspect::Search))
                            .padding(9),
                        primary("Cerca", Message::Inspect(Inspect::Search))
                    ]
                    .spacing(10),
                )
                .push(rule::horizontal(1));
            if app.settings.panel == Panel::Split && !app.local.path.is_empty() {
                content=content.push(title("Confronta cartelle",16)).push(text(format!("{}  ↔  {}",app.local.path,pane.path))).push(text("Include sottocartelle e file nascosti. Nessuna modifica senza conferma.").size(13).style(muted)).push(primary("Mostra differenze",Message::Inspect(Inspect::Compare)));
            } else {
                content = content.push(
                    text("Per confrontare le cartelle, passa alla vista Affianca.")
                        .size(14)
                        .style(muted),
                );
            }
            "Azioni"
        }
        Some(Report::Image(handle)) => {
            content = content.push(
                image(handle.clone())
                    .width(Fill)
                    .content_fit(iced::ContentFit::Contain),
            );
            "Anteprima"
        }
        Some(Report::Text(value)) => {
            content = content.push(text(value).size(14));
            "Anteprima"
        }
        Some(Report::Found(paths)) => {
            content = content.push(text(format!(
                "{} risultati (massimo 200). Seleziona un percorso per aprirne la cartella.",
                paths.len()
            )));
            for path in paths {
                content = content.push(tool(
                    path.as_str(),
                    Message::Navigate(
                        Side::Remote,
                        Navigation::Open,
                        path.parent().as_str().into(),
                    ),
                ));
            }
            "Risultati"
        }
        Some(Report::Plan(jobs, conflicts)) => {
            content=content.push(text(format!("{} elementi da copiare, {} da verificare. Le cartelle mancanti vengono copiate per intero. Nessuna cancellazione o sostituzione.",jobs.len(),conflicts.len())));
            if !jobs.is_empty() {
                content = content.push(
                    row![
                        tool("Solo carica", Message::Apply(Some(Direction::Upload))),
                        tool("Solo scarica", Message::Apply(Some(Direction::Download))),
                        primary("Copia mancanti", Message::Apply(None))
                    ]
                    .spacing(8),
                );
            }
            for job in jobs {
                content = content.push(
                    text(if job.direction == Direction::Upload {
                        format!("↑  {} → {}", job.local.display(), job.remote.as_str())
                    } else {
                        format!("↓  {} → {}", job.remote.as_str(), job.local.display())
                    })
                    .size(14),
                );
            }
            for name in conflicts {
                content = content.push(
                    text(format!("Da verificare · {name}"))
                        .size(14)
                        .style(muted),
                );
            }
            "Differenze"
        }
    };
    let close = if app.tools.task.is_some() {
        tool("Annulla", Message::Back)
    } else {
        back()
    };
    let header = row![title(caption, 23), space().width(Fill), close].align_y(Center);
    container(
        column![header, scrollable(content).height(Fill)]
            .spacing(20)
            .max_width(800),
    )
    .padding(28)
    .center_x(Fill)
    .into()
}

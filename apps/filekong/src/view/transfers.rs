//! Transfer panel: one line per copy, with its own progress, outcome and next step.
use super::*;
use iced::widget::{Column, column, text::Wrapping};

/// Fixed row height, shared by the collapsed panel and the expanded list.
const ROW: f32 = 54.;

/// Remaining time at the average speed, or nothing while it cannot be estimated.
fn remaining(done: u64, total: u64, speed: u64) -> Option<String> {
    let seconds = total.checked_sub(done)?.checked_div(speed)?;
    Some(match seconds {
        0..60 => format!("{} s rimanenti", seconds.max(1)),
        60..3600 => format!("{} min rimanenti", seconds.div_ceil(60)),
        _ => format!("{} h {} min rimanenti", seconds / 3600, seconds % 3600 / 60),
    })
}

/// Known total of an active copy; folders and streamed files have none.
fn total(item: &Item) -> Option<u64> {
    item.job
        .size
        .filter(|size| *size > 0 && item.state == State::Working)
}

/// What a copy is doing now, or how it ended.
fn status(item: &Item) -> String {
    let sample = *item.progress.borrow();
    match &item.state {
        State::Ready => "In attesa".into(),
        State::Working => {
            let mut parts = vec![match total(item) {
                Some(total) => format!("{} di {}", bytes(sample.bytes), bytes(total)),
                None => bytes(sample.bytes),
            }];
            if *item.control.borrow() == Control::Paused {
                parts.push("In pausa".into());
            } else {
                parts.push(format!("{}/s", bytes(sample.speed)));
                parts.extend(
                    total(item).and_then(|total| remaining(sample.bytes, total, sample.speed)),
                );
            }
            parts.join(" · ")
        }
        State::Failed(error) => error.clone(),
        State::Conflict => "Esiste già un elemento con questo nome".into(),
        State::Cancelled => "Annullato".into(),
        State::Done => match item.job.size {
            Some(size) if !item.job.directory => format!("Completato · {}", bytes(size)),
            _ => "Completato".into(),
        },
        State::Restored => "Interrotto alla chiusura".into(),
    }
}

/// Outcome colors: attention only where a decision is needed.
fn signal(state: &State, theme: &Theme) -> Color {
    match state {
        State::Done => tone(theme, color!(0x1f8a45), color!(0x4cd07d)),
        State::Failed(_) | State::Conflict => tone(theme, color!(0xb25900), color!(0xffb14a)),
        State::Working => theme.palette().primary,
        _ => muted(theme).color.unwrap_or(theme.palette().text),
    }
}

/// Direction while copying, then a mark for the result.
fn badge<'a>(item: &'a Item) -> Ui<'a> {
    let path = match (&item.state, item.job.direction) {
        (State::Done, _) => "M5 12.5l4.5 4.5L19 7.5",
        (State::Failed(_) | State::Conflict, _) => "M12 5v9M12 18.5v.1",
        (_, Direction::Upload) => "M12 19V5M6 11l6-6 6 6",
        (_, Direction::Download) => "M12 5v14M6 13l6 6 6-6",
    };
    container(icon(path, 15, |theme| signal(&item.state, theme)))
        .center(30)
        .style(|theme| {
            container::background(signal(&item.state, theme).scale_alpha(0.15))
                .border(border::rounded(15))
        })
        .into()
}

/// Slim bar with the filled part in the accent color, neutral while paused.
fn bar<'a>(done: f32, paused: bool) -> Ui<'a> {
    progress_bar(0.0..=1.0, done)
        .girth(4)
        .style(move |theme| progress_bar::Style {
            background: tone(theme, color!(0xd9d9de), color!(0x4a4a4e)).into(),
            bar: if paused {
                tone(theme, color!(0x9a9aa1), color!(0x8e8e93))
            } else {
                theme.palette().primary
            }
            .into(),
            border: border::rounded(2),
        })
        .into()
}

/// Only the commands that make sense in the current state.
fn commands<'a>(item: &Item) -> Ui<'a> {
    let act = |action| Message::Job(item.id, action);
    let glyph = |path, label, action| icon_button(path, label, Some(act(action)));
    let word = |label: &'static str, action| secondary(label, act(action));
    let mut line = row![].align_y(Center).spacing(4);
    match item.state {
        State::Working => {
            let (path, label, signal) = if *item.control.borrow() == Control::Paused {
                ("M8 5v14l11-7Z", "Riprendi", Control::Running)
            } else {
                ("M9 5v14M15 5v14", "Pausa", Control::Paused)
            };
            line = line
                .push(glyph(path, label, JobAction::Signal(signal)))
                .push(glyph(CROSS, "Annulla", JobAction::Signal(Control::Cancel)));
        }
        State::Conflict => {
            if item.job.direction == Direction::Download && !item.job.directory {
                line = line.push(word("Sostituisci", JobAction::Replace));
            }
            line = line
                .push(word("Conserva entrambi", JobAction::KeepBoth))
                .push(glyph(CROSS, "Salta", JobAction::Dismiss));
        }
        State::Ready => {
            line = line
                .push(glyph(
                    "M5 4h14M12 20V9M7 14l5-5 5 5",
                    "Trasferisci per primo",
                    JobAction::First,
                ))
                .push(glyph(CROSS, "Annulla", JobAction::Dismiss));
        }
        State::Failed(_) | State::Restored => {
            line = line.push(word("Riprova", JobAction::Retry)).push(glyph(
                CROSS,
                "Rimuovi",
                JobAction::Dismiss,
            ));
        }
        State::Done | State::Cancelled => {
            if item.state == State::Done && item.job.direction == Direction::Download {
                line = line.push(glyph(
                    "M21 10V9q0-2-2-2h-7L9 4H4Q2 4 2 6v11q0 2 2 2h6M20 16a3.5 3.5 0 1 1-7 0 3.5 3.5 0 0 1 7 0ZM19 18.5l3 3",
                    if cfg!(target_os = "macos") {
                        "Mostra nel Finder"
                    } else {
                        "Mostra nella cartella"
                    },
                    JobAction::Reveal,
                ));
            }
            line = line.push(glyph(CROSS, "Rimuovi", JobAction::Dismiss));
        }
    }
    line.into()
}

/// Name and destination first, then progress, then the details.
fn transfer(item: &Item, width: f32) -> Ui<'_> {
    let job = &item.job;
    let (name, target, full) = if job.direction == Direction::Upload {
        let folder = job.remote.parent();
        (
            job.local.file_name().map(|n| n.to_string_lossy()),
            folder.name().to_owned(),
            job.remote.as_str().to_owned(),
        )
    } else {
        (
            Some(job.remote.name().into()),
            job.local
                .parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            job.local.display().to_string(),
        )
    };
    let name = name.unwrap_or_default();
    let target = if target.is_empty() { "/" } else { &target };
    let target = names::fit(target, 130., 12.).into_owned();
    // Badge, commands, percentage, destination and padding share the rest of the line.
    let label = names::fit(&name, (width - 420.).max(120.), 13.).into_owned();
    let mut heading = row![
        tooltip(
            row![
                text(label).size(13).wrapping(Wrapping::None),
                text(format!("in {target}")).size(12).style(muted)
            ]
            .align_y(Center)
            .spacing(7),
            text(full).size(12),
            tooltip::Position::Top,
        )
        .padding(6)
        .delay(Duration::from_millis(600))
        .style(hint),
        space().width(Fill)
    ]
    .align_y(Center);
    let mut body = column![].spacing(5).width(Fill);
    let mut progress = None;
    if let Some(total) = total(item) {
        let done = (item.progress.borrow().bytes as f32 / total as f32).min(1.);
        heading = heading.push(
            text(format!("{:.0}%", (done * 100.).floor()))
                .size(12)
                .style(muted),
        );
        progress = Some(bar(done, *item.control.borrow() == Control::Paused));
    }
    let alert = matches!(item.state, State::Failed(_) | State::Conflict);
    let detail = text(status(item))
        .size(11.5)
        .wrapping(Wrapping::None)
        .style(move |theme| {
            if alert {
                text::Style {
                    color: Some(signal(&State::Conflict, theme)),
                }
            } else {
                muted(theme)
            }
        });
    body = body
        .push(heading)
        .push(progress)
        .push(container(detail).clip(true).width(Fill));
    row![badge(item), body, commands(item)]
        .align_y(Center)
        .spacing(12)
        .height(ROW)
        .into()
}

/// Short count for the expanded heading, in the order the user will act on it.
fn summary(jobs: &[Item]) -> String {
    let count = |test: fn(&State) -> bool| jobs.iter().filter(|job| test(&job.state)).count();
    let parts = [
        (count(|s| *s == State::Working), "in corso"),
        (count(|s| *s == State::Ready), "in attesa"),
        (
            count(|s| matches!(s, State::Failed(_) | State::Conflict | State::Restored)),
            "da verificare",
        ),
    ];
    parts
        .iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, label)| format!("{count} {label}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Collapsed, only the copy that matters now; expanded, the whole list under a heading.
pub(super) fn panel(app: &App) -> Ui<'_> {
    let toggle = |path, label| icon_button(path, label, Some(Message::Set(OptionKey::Queue)));
    let content: Ui = if app.settings.queue {
        let finished = app.jobs.iter().any(|job| !job.pending());
        let mut heading = row![
            title("Trasferimenti", 13),
            text(summary(&app.jobs)).size(12).style(muted),
            space().width(Fill)
        ]
        .align_y(Center)
        .spacing(9);
        if finished {
            heading = heading.push(tool("Rimuovi completati", Message::ClearJobs));
        }
        heading = heading.push(toggle("M6 9l6 6 6-6", "Riduci"));
        let mut rows = Column::new();
        for (index, item) in app.jobs.iter().enumerate() {
            if index > 0 {
                rows = rows.push(
                    container(space().height(1).width(Fill))
                        .style(|theme| container::background(line(theme))),
                );
            }
            rows = rows.push(transfer(item, app.size.width));
        }
        let height = (app.jobs.len() as f32 * (ROW + 1.)).min((app.size.height * 0.3).max(ROW));
        let gutter = iced::Padding::ZERO.right(12);
        column![
            heading,
            scroller(container(rows).padding(gutter))
                .width(Fill)
                .height(height)
        ]
        .into()
    } else {
        let current = app
            .jobs
            .iter()
            .find(|job| job.state == State::Working)
            .or_else(|| app.jobs.iter().find(|job| job.pending()))
            .or(app.jobs.last());
        let others = app.jobs.len().saturating_sub(1);
        let more = (others > 0).then(|| {
            text(if others == 1 {
                "1 altro".to_owned()
            } else {
                format!("altri {others}")
            })
            .size(12)
            .style(muted)
        });
        row![
            container(current.map(|item| transfer(item, app.size.width - 80.))).width(Fill),
            more,
            toggle("M6 15l6-6 6 6", "Mostra tutti")
        ]
        .align_y(Center)
        .spacing(4)
        .into()
    };
    column![
        rule::horizontal(1),
        container(content).padding([4, 14]).style(rail)
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    /// Estimates stay readable, and disappear when there is nothing to divide by.
    fn time_left() {
        assert_eq!(remaining(0, 100, 0), None);
        assert_eq!(remaining(200, 100, 10), None);
        assert_eq!(remaining(100, 100, 10).as_deref(), Some("1 s rimanenti"));
        assert_eq!(remaining(0, 610, 10).as_deref(), Some("2 min rimanenti"));
        assert_eq!(
            remaining(0, 7_260, 1).as_deref(),
            Some("2 h 1 min rimanenti")
        );
    }
}

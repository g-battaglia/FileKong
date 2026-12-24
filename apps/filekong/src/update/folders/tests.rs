//! Run desktop messages and their Iced tasks without a window, file picker, or profile store.
use super::*;
use iced::futures::StreamExt;

/// Build a disposable browser and discard the initial persistent-storage request.
pub(in crate::update) fn browser(profile: Profile) -> App {
    let (mut app, _) = App::boot();
    app.store = None;
    app.loading = false;
    app.page = Page::Files;
    app.tabs.push(Tab {
        id: 10,
        access: Access {
            profile,
            secret: "fixture".into(),
            browser: Arc::default(),
        },
        pane: Pane {
            path: "/".into(),
            ..Default::default()
        },
        tree: tree::Tree::default(),
    });
    app
}

/// Execute all command results, including follow-up listings, ignoring native widget effects.
async fn dispatch(app: &mut App, command: Message) {
    let mut pending = vec![app.update(command)];
    while let Some(task) = pending.pop() {
        if let Some(mut actions) = iced_runtime::task::into_stream(task) {
            while let Some(action) = actions.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    pending.push(app.update(message));
                }
            }
        }
    }
}

/// Exercise hit testing in the default software renderer, not just direct command dispatch.
#[cfg(not(feature = "gpu"))]
#[test]
fn right_click_targets() {
    use iced::mouse::{Button, Cursor, Event};
    use iced_runtime::{UserInterface, core::clipboard, user_interface::Cache};

    // The default 960 × 624 layout contains one file-list row and one child in the outline.
    let mut app = browser(Profile::default());
    let tab = &mut app.tabs[0];
    tab.pane.entries = Arc::new(vec![Entry {
        name: "Photos".into(),
        directory: true,
        ..Default::default()
    }]);
    tab.pane.rows = Arc::new(vec![0]);
    tab.tree = tree::Tree::new(&RemotePath::default(), &tab.pane.entries, false);
    let mut renderer = iced::Renderer::new(iced::Font::DEFAULT, iced::Pixels(16.));
    let mut click = |app: &mut App, x, y, button| {
        let position = iced::Point::new(x, y);
        app.pointer = position;
        let mut ui = UserInterface::build(app.view(), app.size, Cache::new(), &mut renderer);
        let mut messages = vec![];
        let events =
            [Event::ButtonPressed(button), Event::ButtonReleased(button)].map(iced::Event::Mouse);
        let _ = ui.update(
            &events,
            Cursor::Available(position),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        drop(ui);
        for message in messages {
            let _ = app.update(message);
        }
    };
    click(&mut app, 480., 148., Button::Right);
    assert!(matches!(app.menu, Some((Menu::Selection(Side::Remote), _))));
    let _ = app.update(Message::CloseMenu);
    click(&mut app, 480., 300., Button::Right);
    assert!(matches!(app.menu, Some((Menu::Directory(_), _))));
    click(&mut app, 520., 319., Button::Left);
    assert_eq!(
        app.folder,
        Some((10, Folder::Remote(RemotePath::default())))
    );
    let _ = app.update(Message::Back);
    click(&mut app, 95., 182., Button::Right);
    let child = RemotePath::default().child("Photos").unwrap();
    assert!(matches!(&app.menu, Some((Menu::Directory(Folder::Remote(p)), _)) if p == &child));
    let _ = app.update(Message::CloseMenu);
    click(&mut app, 32., 182., Button::Left);
    assert!(app.tabs[0].tree.loading(&child));
    assert!(!app.tabs[0].pane.busy);
}

/// Never invent a virtual S3 directory, or use a link as a new folder's parent.
#[test]
fn invalid_destinations() {
    let profile = Profile {
        protocol: Protocol::S3,
        ..Default::default()
    };
    let remote = Folder::Remote(RemotePath::default());
    assert!(!remote.supports_creation(&profile));
    let link = Entry {
        name: "alias".into(),
        directory: true,
        link: true,
        ..Default::default()
    };
    assert!(remote.child(&link).is_none());
    let mut app = browser(profile);
    let _ = app.update(Message::NewFolder(remote));
    assert!(app.folder.is_none() && app.page == Page::Files);
}

/// Local creation must never contact the server or overwrite a conflicting name.
#[tokio::test]
async fn local_background_menu() -> Result<(), Error> {
    let temp = tempfile::tempdir()?;
    let target = Folder::Local(temp.path().into());
    let mut app = browser(Profile::default());
    app.settings.panel = Panel::Split;
    app.local.path = target.path().into();
    dispatch(&mut app, Message::DirectoryMenu(target.clone())).await;
    assert!(matches!(app.menu, Some((Menu::Directory(_), _))));
    dispatch(&mut app, Message::NewFolder(target.clone())).await;
    assert!(app.menu.is_none());
    app.value = "../escape".into();
    dispatch(&mut app, Message::Confirm).await;
    assert!(app.page == Page::Action(Action::Folder) && app.notice.is_some());
    app.value = "Fotografie".into();
    dispatch(&mut app, Message::Confirm).await;
    assert!(app.page == Page::Files && app.notice.is_none());
    assert!(temp.path().join("Fotografie").is_dir());
    assert_eq!(app.local.entries.len(), 1);
    dispatch(&mut app, Message::NewFolder(target)).await;
    app.value = "Fotografie".into();
    dispatch(&mut app, Message::Confirm).await;
    assert!(app.folder.is_some() && app.notice.is_some());
    dispatch(&mut app, Message::Back).await;
    assert!(app.folder.is_none());
    Ok(())
}

/// Expand and create in a sibling on loopback SFTP without navigating the browser or losing selection.
#[tokio::test]
#[ignore = "run with uv run tests/servers.py"]
async fn sftp_outline_creation() -> Result<(), Error> {
    let mut profile = Profile {
        protocol: Protocol::Sftp,
        host: "127.0.0.1".into(),
        user: "tester".into(),
        port: std::env::var("FILEKONG_SFTP")
            .ok()
            .and_then(|p| p.parse().ok())
            .ok_or(Error::Invalid("Server non avviato"))?,
        ..Default::default()
    };
    let Err(Error::Fingerprint(pin)) = Session::connect(&profile, "fixture").await else {
        return Err(Error::Invalid("Impronta SSH non richiesta"));
    };
    profile.fingerprint = Some(pin);
    let mut app = browser(profile);
    let root = RemotePath::default();
    let path = root.child("outline")?;
    dispatch(
        &mut app,
        Message::Navigate(Side::Remote, Navigation::Reload, String::new()),
    )
    .await;
    let index = app.tabs[0]
        .pane
        .entries
        .iter()
        .position(|e| e.name == "review")
        .unwrap();
    dispatch(&mut app, Message::Select(Side::Remote, index)).await;
    dispatch(&mut app, Message::Branch(path.clone())).await;
    assert!(app.tabs[0].tree.expanded(&path));
    let target = Folder::Remote(path.clone());
    dispatch(&mut app, Message::DirectoryMenu(target.clone())).await;
    dispatch(&mut app, Message::NewFolder(target)).await;
    app.value = "Ferie 2026".into();
    dispatch(&mut app, Message::Confirm).await;
    assert!(app.notice.is_none());
    let tab = &app.tabs[0];
    assert_eq!(tab.pane.path, "/");
    assert_eq!(tab.pane.one().unwrap().name, "review");
    assert!(tab.pane.past.is_empty());
    let created = path.child("Ferie 2026")?;
    assert!(tab.tree.rows.contains(&(created, 2)));
    Ok(())
}

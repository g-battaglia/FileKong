//! `FileKong`: one native window, isolated network workers and a recoverable queue.
mod browser;
mod queue;
mod storage;
mod tree;
mod update;
mod view;

use browser::{Navigation, Pane, Side, Sort};
use filekong_core::{Control, Direction, Entry, Profile, Protocol, RemotePath};
use iced::{Element, Subscription, Task, Theme, keyboard, window};
use queue::{Access, Item, State};
use std::{path::PathBuf, sync::Arc, time::Duration};
use storage::{Appearance, Library, Panel, Settings, Store};

/// The interface family. macOS never exposes San Francisco under a public name.
const UI_FONT: iced::Font = if cfg!(target_os = "macos") {
    iced::Font::with_name(SYSTEM_FAMILY)
} else {
    iced::Font::DEFAULT
};
/// Internal family name of the variable system font on macOS.
const SYSTEM_FAMILY: &str = ".SF NS";

/// The text engine matches weights against static faces only, so a semibold title
/// would fall back to an unrelated family. Register that weight of the variable font.
#[cfg(target_os = "macos")]
fn register_semibold() {
    use iced::advanced::graphics::text::{cosmic_text::Weight, font_system};
    let Ok(mut fonts) = font_system().write() else {
        return;
    };
    let db = fonts.raw().db_mut();
    let regular = db.faces().find(|face| {
        face.weight == Weight::NORMAL && face.families.iter().any(|(name, _)| name == SYSTEM_FAMILY)
    });
    if let Some(mut face) = regular.cloned() {
        face.weight = Weight::SEMIBOLD;
        db.push_face_info(face);
    }
}

/// Starts with no network sessions. The operating system owns window decorations.
fn main() -> iced::Result {
    #[cfg(target_os = "macos")]
    register_semibold();
    iced::application(App::boot, App::update, App::view)
        .title("FileKong")
        .default_font(UI_FONT)
        .subscription(App::subscriptions)
        .theme(App::theme)
        .window(window::Settings {
            size: iced::Size::new(960.0, 624.0),
            min_size: Some(iced::Size::new(740.0, 500.0)),
            position: window::Position::Centered,
            #[cfg(target_os = "macos")]
            platform_specific: window::settings::PlatformSpecific {
                titlebar_transparent: true,
                title_hidden: true,
                fullsize_content_view: true,
            },
            exit_on_close_request: false,
            ..Default::default()
        })
        .run()
}

/// A live endpoint and its independent remote navigation state.
struct Tab {
    /// Stable request target across tab switches.
    id: u64,
    /// Authenticated profile and secret.
    access: Access,
    /// Remote history and file selection.
    pane: Pane,
    /// Expanded branches belong exclusively to this session.
    tree: tree::Tree,
}

/// Editable form, independent from any authenticated session.
#[derive(Default)]
struct Form {
    /// Sidebar selection, independent of unsaved changes to the form.
    selected: Option<String>,
    /// Connection parameters excluding password.
    profile: Profile,
    /// Raw address before parsing and validating.
    address: String,
    /// Editable port, permits a temporarily empty field.
    port: String,
    /// Initial folder before validation.
    path: String,
    /// Password or key passphrase; never serialized.
    secret: String,
    /// Show protocol-specific options.
    advanced: bool,
    /// Explicit user opt-in to keychain storage.
    remember: bool,
    /// Separate consent for an unencrypted connection.
    insecure: bool,
    /// Pending host verification, cleared on edits.
    pin: Option<String>,
    /// Unique connection attempt or keychain lookup.
    token: u64,
    /// Prevent duplicate submissions.
    busy: bool,
}

/// Which page is currently in the window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    /// Connection setup or first run.
    Connect,
    /// File browser.
    Files,
    /// Preferences float above the window they were opened from.
    View {
        /// Keep even an unsaved connection draft visible and return to it on close.
        connection: bool,
    },
    /// One focused search, comparison or preview sheet.
    Tools(update::tools::Inspect),
    /// Confirmation for a file operation.
    Action(Action),
    /// Explicit decision when work is still queued.
    Closing,
}
/// File actions requiring a validated name or explicit confirmation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Create a child directory.
    Folder,
    /// Rename the selected entry.
    Rename,
    /// Confirm deletion or moving a local selection to Trash.
    Delete(Side),
    /// Navigate via an editable absolute path.
    Path,
}
/// Text field identity, never the field contents.
#[derive(Clone, Copy)]
enum Field {
    /// Host or full URL.
    Address,
    /// Port number.
    Port,
    /// Login or access key ID.
    User,
    /// Password.
    Secret,
    /// Initial folder.
    Path,
    /// S3 namespace.
    Bucket,
    /// S3 region.
    Region,
    /// Current dialog value.
    Value,
}
/// Preferences toggled from the view page.
#[derive(Clone, Copy)]
enum OptionKey {
    /// Show hidden entries.
    Hidden,
    /// Compact rows.
    Compact,
    /// Modification dates.
    Dates,
    /// File lengths.
    Sizes,
    /// Saved servers.
    Sidebar,
    /// Transfer details.
    Queue,
    /// Back to initial view.
    Reset,
    /// Optional panel.
    Panel(Panel),
    /// Color preference.
    Theme(Appearance),
    /// Percent width of the local pane.
    Split(u16),
    /// Simultaneous transfers.
    Parallel(usize),
    /// Bandwidth cap in KiB per second.
    Limit(u32),
}
/// User decisions on an individual job.
#[derive(Clone, Copy)]
enum JobAction {
    /// Control an active job.
    Signal(Control),
    /// Explicit restart from the beginning.
    Retry,
    /// Overwrite a single local file.
    Replace,
    /// Pick a different name without overwriting.
    KeepBoth,
    /// Prioritize a queued job.
    First,
    /// Select the downloaded item in the desktop file manager.
    Reveal,
    /// Remove an inactive job.
    Dismiss,
}
/// Distinguishes first-contact SSH prompts from ordinary diagnostics.
#[derive(Clone)]
enum Failure {
    /// Present for initial SSH contact only.
    Pin(String),
    /// Displayable action failure.
    Other(String),
}
/// Exactly one target, even if a different row was selected before a background click.
#[derive(Clone)]
enum Menu {
    /// Toolbar popover for remote actions, including recursive search and comparison.
    Actions,
    /// Commands on selected file rows.
    Selection(Side),
    /// Commands on the background directory or a named sidebar branch.
    Directory(update::folders::Folder),
}

/// Effects produce messages with stable request IDs; no debug-printable secrets.
#[derive(Clone)]
enum Message {
    /// Initialize the view and restore paused jobs.
    Loaded(Result<(Library, Settings), String>),
    /// Background persistence or credential result.
    Saved(Result<(), String>),
    /// Edit a connection or action field.
    Edit(Field, String),
    /// Change transport and suggested port.
    Protocol(Protocol),
    /// Open or close extra options.
    Advanced,
    /// Require active FTP.
    Active(bool),
    /// Save a secret to the system keyring.
    Remember(bool),
    /// Authorize one plaintext login.
    Insecure(bool),
    /// Request a key or CA file.
    PickKey,
    /// An optional file from the native chooser.
    Key(u64, Option<PathBuf>),
    /// Load an existing profile or a clean form.
    Form(Option<usize>),
    /// Save or unpin a server separately from folder bookmarks.
    PinServer,
    /// Clear last-used metadata, not saved profiles or SSH trust.
    ClearHistory,
    /// Copy the challenge for out-of-band verification.
    CopyPin,
    /// Reject a first-contact challenge without forgetting the connection form.
    Reject,
    /// Drag the native window from the unified toolbar.
    Drag,
    /// Toggle the zoom state from the title area.
    Zoom,
    /// Populate a blank password only for its original profile.
    Password(u64, Option<String>),
    /// Submit the connection form.
    Connect,
    /// Trust a verified SSH key and reconnect.
    Trust,
    /// Initial listing or connection error.
    Connected(u64, Access, Result<Arc<Vec<Entry>>, Failure>),
    /// Activate a different session.
    Tab(usize),
    /// Drop the active session if idle.
    Disconnect,
    /// Return from a dialog.
    Back,
    /// Open the view preferences.
    Preferences,
    /// Change and persist one view setting.
    Set(OptionKey),
    /// Toggle a bookmark for the explicitly targeted folder.
    Bookmark(RemotePath),
    /// Expand or collapse one sidebar branch without navigating.
    Branch(RemotePath),
    /// A directory read for the tree only, scoped to a session and request.
    Children(u64, u64, RemotePath, Result<Arc<Vec<Entry>>, String>),
    /// Keep the virtualized outline aligned with the sidebar viewport.
    TreeScroll(f32),
    /// Open context commands for an explicit directory.
    DirectoryMenu(update::folders::Folder),
    /// Copy the path of a directory without changing the selection.
    CopyPath(String),
    /// Start editing a new folder name within the specified parent.
    NewFolder(update::folders::Folder),
    /// Refresh only the parent in which a folder was created.
    Created(u64, update::folders::Folder, Result<(), String>),
    /// Navigate to a saved folder.
    Favorite(usize),
    /// Start a new listing.
    Navigate(Side, Navigation, String),
    /// Complete the requested listing if still relevant.
    Listed(u64, String, Navigation, Result<Arc<Vec<Entry>>, String>),
    /// Change the active filter.
    Filter(Side, String),
    /// Update column sorting.
    Sort(Side, Sort),
    /// Complete an off-thread filter or sort.
    Projected(u64, Arc<Vec<usize>>),
    /// Record a scroll position for virtualization.
    Scroll(Side, f32),
    /// Select a row without initiating a transfer.
    Select(Side, usize),
    /// Open a folder, or show details for a file.
    Open(Side, usize),
    /// Open the menu for the clicked row, preserving an existing group selection.
    Context(Side, usize),
    /// Forget finished and cancelled copies, never the files.
    ClearJobs,
    /// Escape pressed inside a text field closes the sheet that contains it.
    Cancel,
    /// Dismiss a context menu without acting on the underlying row.
    CloseMenu,
    /// Open the toolbar menu without leaving the current file list.
    Tools,
    /// Show the query or comparison sheet without starting a network operation.
    ShowTool(update::tools::Inspect),
    /// Inspect the current item or folder.
    Inspect(update::tools::Inspect),
    /// Complete an inspection if still current.
    Report(u64, Arc<update::tools::Report>),
    /// Confirm copies of absent files in the requested direction.
    Apply(Option<Direction>),
    /// Copy the selected full paths, one per line.
    Clipboard(Side),
    /// Report the result of a confirmed batch and refresh its original pane.
    Removed(Side, u64, String, Result<(), String>),
    /// Open a file operation dialog.
    Action(Action),
    /// Confirm a pending action.
    Confirm,
    /// A remote mutation finished.
    Changed(u64, Result<(), String>),
    /// Native picker or selected files.
    Copy(Direction),
    /// Selected local sources and current remote destination.
    Upload(u64, RemotePath, Vec<PathBuf>),
    /// Destination chosen for a download.
    Download(u64, RemotePath, Vec<Entry>, Option<PathBuf>),
    /// An operation on the queue.
    Job(u64, JobAction),
    /// Worker finished, failed or was cancelled.
    Finished(u64, State),
    /// Desktop appearance changes do not reset user choices.
    SystemTheme(iced::theme::Mode),
    /// A coalesced progress repaint while transfers are active.
    Tick,
    /// Unhandled keyboard or native file drop event.
    Event(iced::Event),
    /// Dismiss the current notice.
    Dismiss,
    /// Handle the OS close button.
    Close,
    /// Persist before exiting.
    Exit,
    /// Exit after a successful flush.
    Flushed(Result<(), String>),
}
impl std::fmt::Debug for Message {
    /// Iced debug tools must never see entered or retrieved credentials.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", std::mem::discriminant(self))
    }
}

/// All desktop UI state. Network handles stay on asynchronous workers.
struct App {
    /// Page to render.
    page: Page,
    /// Connection draft.
    form: Form,
    /// User-selected appearance and layout.
    settings: Settings,
    /// Last observed OS preference.
    system_theme: iced::theme::Mode,
    /// Saved profiles and bookmarks.
    library: Library,
    /// Local storage, absent if recovery failed.
    store: Option<Store>,
    /// True until the first read finishes.
    loading: bool,
    /// Monotonic identity for effects and jobs.
    sequence: u64,
    /// Open connections.
    tabs: Vec<Tab>,
    /// Currently displayed session.
    active: usize,
    /// Local pane shared between sessions.
    local: Pane,
    /// Keyboard focus for file commands.
    focus: Side,
    /// Modifiers for mouse selection.
    modifiers: keyboard::Modifiers,
    /// Last cursor location in logical window coordinates.
    pointer: iced::Point,
    /// Anchor fixed at the secondary click, never following subsequent movement.
    menu: Option<(Menu, iced::Point)>,
    /// Vertical scroll offset of the visible sidebar in logical pixels.
    tree_offset: f32,
    /// Session and parent captured when opening the new folder sheet.
    folder: Option<(u64, update::folders::Folder)>,
    /// Immutable targets shown in the confirmation dialog.
    removal: Option<update::removal::Removal>,
    /// Outstanding and recently completed transfers.
    jobs: Vec<Item>,
    /// Latest diagnostic, dismissible.
    notice: Option<String>,
    /// Editable text for the current remote operation.
    value: String,
    /// Current read-only inspection and cancellation handle.
    tools: update::tools::Tools,
    /// Window dimensions in logical pixels.
    size: iced::Size,
}

impl App {
    /// Builds the native interface immediately while storage loads off-thread.
    fn boot() -> (Self, Task<Message>) {
        let store = Store::open();
        let worker = store.clone();
        let load = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    worker
                        .ok_or_else(|| "Cartella dati non disponibile".to_string())?
                        .load()
                        .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())?
            },
            Message::Loaded,
        );
        let initial = Form {
            port: "21".into(),
            path: "/".into(),
            ..Default::default()
        };
        (
            Self {
                page: Page::Connect,
                form: initial,
                settings: Settings::default(),
                system_theme: iced::theme::Mode::None,
                library: Library::default(),
                store,
                loading: true,
                sequence: 0,
                tabs: vec![],
                active: 0,
                local: Pane::default(),
                focus: Side::Remote,
                modifiers: keyboard::Modifiers::default(),
                pointer: iced::Point::ORIGIN,
                menu: None,
                tree_offset: 0.,
                folder: None,
                removal: None,
                jobs: vec![],
                notice: None,
                value: String::new(),
                tools: Default::default(),
                size: iced::Size::new(960.0, 624.0),
            },
            Task::batch([load, iced::system::theme().map(Message::SystemTheme)]),
        )
    }
    /// Derives control colors from the same palette as the browser chrome.
    fn theme(&self) -> Theme {
        use iced::{color, theme::Palette};
        let dark = match self.settings.theme {
            Appearance::System => self.system_theme == iced::theme::Mode::Dark,
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        let palette = if dark {
            Palette {
                background: color!(0x232325),
                text: color!(0xf5f5f7),
                primary: color!(0x409cff),
                success: color!(0x67d8b8),
                ..Palette::DARK
            }
        } else {
            Palette {
                background: color!(0xffffff),
                text: color!(0x1d1d1f),
                primary: color!(0x006ee6),
                success: color!(0x087960),
                ..Palette::LIGHT
            }
        };
        Theme::custom(
            if dark {
                "FileKong notte"
            } else {
                "FileKong neve"
            },
            palette,
        )
    }
    /// No polling or animation clock while idle.
    fn subscriptions(&self) -> Subscription<Message> {
        let mut events = vec![
            iced::event::listen_with(|event, status, _| {
                // Hovering a scrollable can consume pointer events. Always retain
                // window coordinates, but never steal keys from focused fields.
                if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::CursorMoved { .. })
                ) || status == iced::event::Status::Ignored
                {
                    Some(Message::Event(event))
                } else if matches!(
                    event,
                    iced::Event::Keyboard(keyboard::Event::KeyPressed {
                        key: keyboard::Key::Named(keyboard::key::Named::Escape),
                        ..
                    })
                ) {
                    Some(Message::Cancel)
                } else {
                    None
                }
            }),
            iced::system::theme_changes().map(Message::SystemTheme),
            window::close_requests().map(|_| Message::Close),
        ];
        if self
            .jobs
            .iter()
            .any(|j| j.state == State::Working && *j.control.borrow() == Control::Running)
        {
            events.push(iced::time::every(Duration::from_millis(100)).map(|_| Message::Tick));
        }
        Subscription::batch(events)
    }
    /// Routes widget creation to a presentation-only module.
    fn view(&self) -> Element<'_, Message> {
        view::window(self)
    }
}

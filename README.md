# FileKong

A native desktop file transfer client for **macOS and Linux**, built with Rust and [Iced](https://iced.rs/). Browse a server in one pane, or put a local folder alongside it when you need to compare or copy files. No webview, background service or FileKong account.

![FileKong browsing an SFTP folder with a download in progress, light appearance](docs/images/browser.png)

**Early development · 0.1.0.** The interface is currently in Italian. Screenshots show the native interface with fictional servers and sample files. They are not bundled with the application.

## Connecting

1. Choose **Nuova connessione**, select the protocol and enter the address. Use the separate password field, never a password in a URL.
2. Open **Avanzate** for an initial folder, an SSH private key, a private CA or FTP active mode. For SFTP, leaving both password and key empty selects the SSH agent.
3. Select **Connetti**. On first SSH contact, compare the displayed fingerprint with one obtained independently from the server administrator. Do not accept a mismatch.
4. In the sidebar, click a disclosure arrow to expand a remote folder without leaving the current directory. Click the folder name to open it. **Inizio** returns to the initial folder. The bookmark button adds the current folder to this server’s favorites. The eject button beside the server name disconnects.
5. Right-click empty space and choose **Nuova cartella…** or press **⇧⌘N** on macOS (**Ctrl+Shift+N** on Linux). Right-click a sidebar folder to create inside it directly. S3 prefixes appear when you upload an object, not as empty folders.
6. Select a file and choose **Scarica** to download, or **Carica** to upload. The split-pane icon (**Affianca**) puts a local folder alongside the server. **Azioni** (•••) opens a menu with the commands for the current selection, recursive search (**⇧⌘F**, or **Ctrl+Shift+F** on Linux) and folder comparison.

![Connection editor in dark mode with pinned and recent servers](docs/images/connections.png)

Successful sessions appear under **Recenti**. Pin an endpoint with **Aggiungi ai preferiti** to keep it at the top, even before connecting. Clearing recent history retains saved server configurations, bookmarks and SSH pins. Selecting a profile fills in the form; it does not connect automatically.

## What works

| Protocol | Default port | Notes |
| --- | ---: | --- |
| Explicit FTPS | 21 | Default. Requires TLS on both control and data connections. |
| Implicit FTPS | 990 | TLS from the first byte. Select this mode explicitly. |
| FTP | 21 | Plaintext. Requires confirmation before login. |
| SFTP | 22 | Password, private key or agent; host key checks. |
| WebDAV | 443 / 80 | HTTPS by default. HTTP requires plaintext consent. |
| S3-compatible storage | 443 | HTTPS endpoint, bucket, region and access keys. Prefixes are not directories. |

- Independent server tabs, searchable lists, multi-selection, hidden files, sorting, compact rows and optional metadata columns.
- Right-click a file (or Control-click on macOS) for actions on the current selection. Review up to 100 items per deletion. Remote deletion is permanent and never recursive. Local items go to the system Trash (requires `gio` on Linux). If Trash is unavailable, FileKong leaves them in place.
- File and directory transfers with bounded buffers, pause, cancellation, queue priority, per-server concurrency and bandwidth settings. The transfer panel shows progress and remaining time, and reveals finished downloads in the Finder or file manager. Interrupted jobs can be restarted manually after reopening the app.
- Explicit image and UTF-8 text previews, without executing remote content. Folder comparison proposes missing items; it does not delete or automatically resolve conflicting versions.
- Profiles, bookmarks and pending work are local SQLite data. Appearance preferences live in `view.toml`. Password storage is opt-in using macOS Keychain or Linux Secret Service. Without a working keyring, secrets remain in memory.

**Limitations:** this is not a backup system. Pausing a live connection is distinct from byte-offset recovery after a restart. Folder comparison does not track a historical sync baseline. Remote rename and replacement guarantees depend on the server. Test on non-critical data first. Windows is not currently targeted.

## Build from source

Install current stable Rust with [rustup](https://rustup.rs/). On macOS install the Xcode command line tools. On Debian/Ubuntu install the native build dependencies:

```sh
sudo apt-get install build-essential cmake pkg-config libdbus-1-dev libxkbcommon-dev libwayland-dev libx11-dev
```

```sh
cargo run --release --locked -p filekong
```

The regular Cargo build uses the software renderer. To build with the GPU backend instead:

```sh
cargo run --release --locked -p filekong --no-default-features --features gpu
```

For a local `.app` and `.dmg`, run `bash packaging/macos.sh` with [resvg](https://github.com/linebender/resvg) and Python 3 installed. The macOS package uses the GPU renderer. On Linux, `bash packaging/linux.sh` builds a Debian package and, if `appimagetool` is installed, an AppImage. Artifacts are written to `dist/`. These builds are not Developer ID signed or notarized.

## Development

- `crates/filekong-core` — validated paths, profiles, comparison rules and bounded transfer streaming.
- `crates/filekong-providers` — protocol sessions, directory listings, staging and file publication.
- `apps/filekong` — Iced views, navigation, job scheduling, system dialogs, preferences and storage.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps --document-private-items --locked
```

The network test is intentionally skipped by the ordinary unit suite. With [uv](https://docs.astral.sh/uv/) and OpenSSL available, run:

```sh
uv run tests/servers.py
```

It starts disposable loopback servers for FTP, both FTPS modes, SFTP, WebDAV over HTTP and HTTPS, and an S3 emulator (Moto). It exercises binary and empty files, Unicode names, conflict handling, certificate rejection and changed SSH keys. No production credentials are needed. Emulator coverage does not establish interoperability with every NAS, hosting provider or cloud service.

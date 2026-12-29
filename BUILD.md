# Building dmlive Checker

Use Windows 10 or 11 x64, stable Rust for `x86_64-pc-windows-msvc`, Visual Studio Build Tools with Desktop development with C++ and the Windows SDK. The SDK supplies the resource compiler, the linker import libraries and the Windows SQLite binding. This build was tested with Rust 1.101.0.

Run commands from the directory containing `Cargo.toml`. Keep `Cargo.lock` under version control. Add `--offline` to Cargo commands when dependencies are already cached.

## Build and test

```powershell
cargo build --locked --release
cargo test --locked --release -- --test-threads=1
cargo test --locked --release --features ui-tests --test ui_e2e -- --test-threads=1
```

The first test command covers the library and the transfer tests. Transfer tests bind an ephemeral loopback port and serve generated ZIPs. Windows socket error 10013 means the local connection was denied. Rerun the affected tests with `cargo test --locked --release --test transfer_http -- --test-threads=1` in an environment that permits loopback.

The UI suite requires an interactive desktop. It starts test copies with temporary profiles and a separate single-instance event. Leave the live network tests and the Windows sign-in registry test disabled during routine runs. The latter requires a clean test account. Build the production executable again without `ui-tests` after running the UI suite.

## Search benchmark

```powershell
cargo test --locked --release --features ui-tests --test ui_e2e catalogue_search_timing -- --ignored --exact --nocapture
```

The benchmark uses 1,200 synthetic packages and verifies row counts after 80 timed search changes. It measures the synchronous Windows messages including filtering and sorting. It does not time the next paint, startup or network access. Compare results on the same desktop under similar load.

## Release packaging

Update the package version in `Cargo.toml`, refresh `Cargo.lock` and keep the resource version in `assets/app.rc` and the user guide heading in sync. Run the tests above, then use Python 3.11 or newer.

```powershell
python scripts/package.py
```

The script creates a Windows x64 MSI and a verified source archive under `dist`. It uses the system cabinet and Windows Installer APIs. Pass `--offline` for cached dependencies.

## Other platforms

On Linux or macOS with Python 3.11+ and Tk, run `python3 desktop/checker.py`. Use `python3 -m unittest discover -s desktop` for tests. The desktop edition shares the release version, artwork and tour data. See the [installer workflow](.github/workflows/installers.yml) for the build environments.

Run the Desktop UI checks workflow manually to exercise macOS and Linux with a synthetic collection. The workflow checks filtering, header resizing, nested dialog cancellation, Reader zoom and panning, page switching and selective moves. It saves window screenshots as artifacts. Inspect both platforms after switching tabs and opening About and Storage, since a mapped control can still fail to paint. The desktop-ui-tests branch also publishes the captures to ui-previews. Linux requires Xvfb, ImageMagick, Tk and Pillow. macOS uses AppKit and the Xcode command line tools.

## Publishing installers

Update the version in the Windows files above, `release/NOTES.md` and `release/VERSION` together. Changing the release version or notes on main builds all five packages. To test packaging without publishing, run **Build installers** from Actions and leave **Publish** off. The release job checks the filenames and version, generates SHA-256 checksums, uploads the files as a draft and publishes only after all jobs succeed. Use a new version for each release. Installers are unsigned.

## Code map

- `src/catalog.rs` reconciles the folder scan and the wiki index. A provisional local result cannot consume a notification.
- `src/ui/catalog_view.rs` holds display records, search text and sort keys. The native owner-data list requests visible text and tracks selection by package identity.
- `src/ui/technical/index.rs` reuses page summaries by package name, source URL and revision. ZIP summaries depend on path, length and modification time. These caches live in memory and disappear at exit.
- `src/wiki/offline.rs` checks revision batches and retries missing images. `src/wiki/storage` contains the SQLite binding and legacy import. A worker can reuse a connection without holding a transaction during a network request.
- `src/state.rs` stores settings, inventory and queue data. The Reader database is independent. A damaged state file is set aside only after the backup parses successfully.
- `src/ui/tours.rs` proposes existing subfolders up to four levels deep. `src/ui/dialogs/manager.rs` holds the editable draft. The queue captures each destination and its collection root before a transfer starts. Only the concert folder can be created on demand. A missing tour folder stops the transfer.
- `src/ui/dialogs/picker.rs` opens the native Explorer folder dialog. Test a pasted folder path, a canceled selection and a path outside the collection. Confirm that Storage is the only settings page with the app data shortcut.
- `src/transfer.rs` and `src/archive.rs` handle transfers, resume validation, archive checks and extraction.

## Manual checks before publishing

Test a fresh profile and a copy of an existing profile. Confirm light and dark colors, keyboard navigation, reordered columns, a narrow window, a scaled display, and selection after filtering. Try a disconnected drive and an offline Reader page with images. Verify tray exit, restart, pause and resume. Review the final archives for local data and check the version in the title bar and file properties.

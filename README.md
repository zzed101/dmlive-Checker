<div align="center">

<a href="https://github.com/zzed101/dmlive-Checker/releases/latest"><img src="assets/dm-live-logo-check.svg" width="136" height="136" alt="dm/live"></a>

<h1>dmlive Checker</h1>

**Compare your Depeche Mode recordings with the [DM Live wiki](https://dmlive.wiki/), and find the sources missing from your collection.**

[![Latest release](https://img.shields.io/github/v/release/zzed101/dmlive-Checker?label=Release&color=7953a9&style=for-the-badge)](https://github.com/zzed101/dmlive-Checker/releases/latest)
[![Installer builds](https://img.shields.io/github/actions/workflow/status/zzed101/dmlive-Checker/installers.yml?branch=main&label=Installers&style=for-the-badge)](https://github.com/zzed101/dmlive-Checker/actions/workflows/installers.yml)
[![Downloads](https://img.shields.io/github/downloads/zzed101/dmlive-Checker/total?color=7953a9&style=for-the-badge)](https://github.com/zzed101/dmlive-Checker/releases)

**[Download](https://github.com/zzed101/dmlive-Checker/releases/latest) · [Install](#installation) · [Documentation](DOCS.md) · [Release notes](https://github.com/zzed101/dmlive-Checker/releases) · [Build from source](#build-from-source) · [Community testing](#community-testing) · [Report a problem](https://github.com/zzed101/dmlive-Checker/issues)**

</div>

[![Recordings showing audience and matrix sources, formats and sizes across the Memento Mori Tour](assets/dlc-main.png)](assets/dlc-main.png)

*Windows 2.16.0, showing a collector’s library. Open any screenshot at full size to read the columns.*

## Community testing

Have a show that the checker gets wrong? The most useful examples are two editions of the same source, renamed folders and recordings with unusual lineage.

1. Try a **copy** of a few known ZIPs and extracted folders. Leave **Delete ZIP after extraction** off.
2. Compare the rows against the source pages. Try a rescan, then extract one ZIP and check the result.
3. [Report a problem](https://github.com/zzed101/dmlive-Checker/issues/new/choose) with your app version, operating system, wiki page, expected result and what happened. Remove private paths from screenshots. Please don’t upload recordings.

## Installation

Open the **[latest release](https://github.com/zzed101/dmlive-Checker/releases/latest)** and expand **Assets**. Download one installer. The source archives are for developers.

| System | Choose the file ending in | Install and open |
| --- | --- | --- |
| Windows 10 or 11 | `Windows-x64.msi` for most PCs, `Windows-arm64.msi` for Windows on ARM, or `Windows-x86.msi` for 32-bit Windows | Double-click the MSI. Choose the installation folder and whether to create a desktop shortcut. Click **Install**, then **Finish**. Open **dmlive Checker** from Start. |
| macOS, Apple silicon or Intel | `macOS-universal.pkg` | Open the package and follow Installer. Launch **dmlive Checker** from Applications. |
| Debian or Ubuntu with Python 3.10+ | `_all.deb` | Open the package in your software installer. Click **Install**, then search for **dmlive Checker** in the applications menu. |

> [!NOTE]
> The installers are unsigned. Windows or macOS may warn you or block installation. Each release includes `SHA256SUMS.txt` for checking downloads.

**Updating?** Choose **Settings → About → Check for updates**. To install a release manually, quit the running copy first. On Windows, right-click the tray icon and choose **Exit**.

## First scan

1. Choose the top folder of your collection. Subfolders count. If you’re starting from scratch, choose an empty folder.
2. Save your settings and let the first scan finish. **Check now** refreshes the wiki index. **Rescan folder** checks your local files.
3. Choose **Missing** on **Recordings**. Select the sources you want and click **Download**. You can follow their progress on **Downloads**.

The first check can take a while. It also starts saving wiki pages and images for offline use. The app only downloads recording ZIPs you queue.

## Working with recordings

- **Compare releases.** One source can have several editions. Filter by tour, recording type, format, codec, quality or size. Right-click a heading to choose columns.
- **Unpack an existing collection.** **Recordings → Find and extract ZIPs…** checks the entire recording folder, including subfolders. Extract selected ZIPs or all eligible ones. Minimize the progress window to keep browsing.
- **Organize by show.** Assign tour folders and choose how to name concert folders. Preview moves before changing existing files.
- **Read the source notes.** Right-click a recording to open its source or concert article. View photos, save images or export Markdown.

### Screenshots

| [Downloads](assets/dlc-downloads.png) | [Offline Reader](assets/dlc-reader.png) | [Bulk extraction](assets/dlc-zips.png) |
| --- | --- | --- |
| [![Completed ZIP downloads and transfer sizes](assets/dlc-downloads.png)](assets/dlc-downloads.png) | [![Los Angeles, 4 August 1990, Source 1 with artwork and lineage](assets/dlc-reader.png)](assets/dlc-reader.png) | [![Selected archives and their output folders](assets/dlc-zips.png)](assets/dlc-zips.png) |

Since these screenshots were taken, the extraction window has gained separate percentages for the current file, ZIP and selection. The Reader article and artwork come from [DM Live’s Los Angeles source page](https://dmlive.wiki/wiki/1990-08-04_Dodgers_Stadium,_Los_Angeles,_CA,_USA/Source_1).

**[Read the user guide](DOCS.md)** · [Matching rules](DOCS.md#matching) · [Download recovery](DOCS.md#downloads) · [ZIP extraction](DOCS.md#extraction) · [Folder patterns](DOCS.md#organization) · [Offline Reader](DOCS.md#reader)

## Build from source

Clone the repository or unpack the source archive. Run the commands from the project root.

**Windows** requires stable Rust with the MSVC toolchain, Visual Studio C++ Build Tools and the Windows SDK.

```powershell
cargo build --locked --release
.\target\release\dmliveChecker.exe
```

**macOS and Linux** use Python and Tk. With Python 3.11+, Tk and Pillow installed, run the desktop client directly.

```sh
python3 desktop/checker.py
```

See [BUILD.md](BUILD.md) for tests, packaging and release checks.

---

Independent project. No recordings are bundled. Wiki articles, photographs and recording credits belong to their contributors.

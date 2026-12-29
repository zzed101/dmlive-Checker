<div align="center">

<a href="#readme"><img src="assets/dm-live-logo-check.svg" width="146" height="146" alt="dm/live"></a>

<h1>dmlive Checker</h1>

[![Latest release](https://img.shields.io/github/v/release/zzed101/dmlive-Checker?label=Latest&color=369653&style=for-the-badge)](https://github.com/zzed101/dmlive-Checker/releases/latest)
[![Installer builds](https://img.shields.io/github/actions/workflow/status/zzed101/dmlive-Checker/installers.yml?branch=main&label=Installers&style=for-the-badge)](https://github.com/zzed101/dmlive-Checker/actions/workflows/installers.yml)
[![Downloads](https://img.shields.io/github/downloads/zzed101/dmlive-Checker/total?color=8654bd&style=for-the-badge)](https://github.com/zzed101/dmlive-Checker/releases)
[![DM Live wiki](https://img.shields.io/badge/DM_Live-Wiki-8654bd?style=for-the-badge)](https://dmlive.wiki/)

**[Download the latest release](https://github.com/zzed101/dmlive-Checker/releases/latest)** · [Installation](#install) · [Windows guide](Readme.txt) · [Report a problem](https://github.com/zzed101/dmlive-Checker/issues)

</div>

**dmlive Checker** compares your local collection with the [DM Live wiki](https://dmlive.wiki/). Find missing recordings, download individual sources and group them by tour and concert. Read source notes and browse photos offline.

## Table of contents

- [Installation](#install)
  - [Platform differences](#platform-differences)
  - [First check](#first-check)
- [Find a recording](#find-a-recording)
- [Download and extract](#download-and-extract)
- [Organize by tour and concert](#organize-by-tour-and-concert)
  - [Move existing recordings](#move-existing-recordings)
- [Offline Reader](#offline-reader)
- [Software updates](#software-updates)
- [Privacy and credits](#privacy-and-credits)
- [Build from source](BUILD.md)

## Install

Choose an installer under **[Assets](https://github.com/zzed101/dmlive-Checker/releases/latest)** on the latest release page. Most Windows PCs use **Windows-x64.msi**.

| System | File to choose | Installation |
| --- | --- | --- |
| Windows 10 or 11, most Intel and AMD PCs | `Windows-x64.msi` | Choose an installation folder, click **Install**, then **Finish**. Open dmlive Checker from Start. |
| Windows on ARM | `Windows-arm64.msi` | Use the native ARM64 installer. |
| 32-bit Windows 10 | `Windows-x86.msi` | Choose this for a 32-bit operating system. |
| macOS on Apple silicon or Intel | `macOS-universal.pkg` | Run the package, then open the app in Applications. |
| Debian or Ubuntu with Python 3.10+ | `_all.deb` | From the download directory, run `sudo apt install ./dmlive-checker_*_all.deb`. |

These installers are unsigned. Windows or macOS may display a publisher warning or block installation. The release includes `SHA256SUMS.txt` for checking file integrity. To upgrade from a portable Windows copy, **Exit** from the tray first. After installation, save Settings once to refresh the sign-in path.

### Platform differences

All editions support multi-selection, search, filters, a download queue, verified extraction, concert naming patterns, tour assignments and the Reader. Each edition keeps its own settings.

**Windows** adds tray notifications, parallel transfers, recovery of partial downloads, additional technical columns and automatic synchronization of the offline library.

**macOS and Linux** download one recording at a time. Pause and resume while the app is running. If you quit, the queue is saved and unfinished files restart from the beginning. Open a Reader article once to save it for offline use.

[macOS screenshots](https://github.com/zzed101/dmlive-Checker/tree/707808bd98f8858b7229911a01e3324144f6e87f/previews/screenshots-macOS) · [Linux screenshots](https://github.com/zzed101/dmlive-Checker/tree/707808bd98f8858b7229911a01e3324144f6e87f/previews/screenshots-Linux)

### First check

1. Choose the top folder of your collection. The scan includes its subfolders. An empty folder works too.
2. On Windows, choose **Save & scan**. The first check also caches articles and illustrations for offline reading. This can take time and use substantial bandwidth. Click the status line to see progress.
3. Choose **Missing**, search for a date or venue and select the sources you want. Click **Download**. A catalogue check never downloads recording ZIPs automatically.
4. Use **Rescan folder** after adding or moving files outside the app. **Check now** also refreshes the wiki catalogue.

The checker recognizes a ZIP by its original filename. For an extracted copy, keep the same name without `.zip` on the containing folder. **ZIP** and **Folder** can both match a recording. A match tells you a copy exists. It does not verify the audio or video inside.

## Find a recording

Try **Missing → Filters → Audience** and select a tour. Type a city in the search bar. On macOS and Linux use **Apply** to confirm filter choices or **Reset** to clear them.

Right-click a heading to choose columns. Drag headings to reorder, drag dividers to resize and click a heading to sort. The app remembers your Recordings layout. Windows also saves your Downloads layout.

- **File format** and **Codec** describe the distributed files. On Windows, **Source format** describes the original medium when known. **Quality** summarizes available resolution or bitrate information.
- **No tour** covers standalone releases such as demo tapes. **Unknown** means there was insufficient information to assign a tour.
- On Windows, **Zipped size** uses the wiki listing. An extracted folder provides the local unzipped size when available. Treat estimates as guides.

## Download and extract

By default the ZIP stays intact. Enable **Extract downloads** for automatic extraction. This also makes **Delete ZIP after extraction** available. Deletion is off by default. When enabled, the app reads the finished files back and compares every file’s size and CRC-32 with the archive before removing it. Failed verification leaves the ZIP in place.

On Windows, set the number of simultaneous files and connections on **Downloads**. Pause and resume there. Resuming from a partial file requires server support. Settings for new jobs do not silently change queued destinations. **Add link…** accepts a wiki source page or a direct ZIP URL. Only queue files you have permission to download.

On macOS and Linux, **Add link…** accepts a direct DM Live ZIP URL. Select a row on **Downloads** and choose **Remove selected** to stop a transfer or remove a waiting item.

## Organize by tour and concert

Open **Settings → Manage tour folders…** on Windows. Review the suggested matches or double-click a tour to assign an existing subfolder. Enable **Automatically move release to tour folder** to use those assignments for new downloads. Unassigned tours use the recording folder.

On macOS and Linux, open **Settings** and choose **Find folders** or select a tour and click **Choose folder…**. Save your assignments before reviewing moves.

**Use concert folders** groups sources by show. It works independently or inside assigned tours. The ZIP goes into its final location before extraction. For example, two Rose Bowl sources can share the folder `1988-06-18 Rose Bowl, Pasadena, CA, USA`.

On Windows, **Folder naming…** previews your own pattern. On other platforms edit **Concert folder pattern** in Settings. Try `[%date%] %CITY%{, %state%} - %venue%` for a bracketed date and uppercase city. Braces omit a segment when its field is empty.

### Move existing recordings

When transfers finish, open **Settings → Review moves…** on Windows or **Review moves…** on macOS and Linux. Compare the current and proposed paths. Use Ctrl-click (Command-click on Mac) for individual rows or Shift-click for a range. Choose **Move selected…** and check the count before confirming. **Move all…** includes every eligible row, including those outside the selection.

The app skips duplicates and never replaces an existing item. Confirmed moves take effect immediately, even if you later cancel Settings. Empty parent folders stay in place.

**By date** marks a release whose name differs from the current catalog. The artist prefix and date must point to a single concert and tour. Check the proposed destination carefully. This match groups recordings by show without identifying a specific source. After confirmation, successful moves disappear from the list. Skipped entries stay visible with a reason.

## Offline Reader

Right-click a recording and choose **Read recording info** for that source or **Read concert info** for its parent show. On macOS and Linux, the Reader caches the article and supported wiki images on first use. Choose **Refresh** to request the latest revision. Click an image to enlarge or save it, or use **Save Markdown…** for the article.

**Windows** lets you switch between pages, browse the gallery, zoom with the wheel and drag to pan. Save a picture, export all images or save the article as Markdown. Open the original page for embedded media and full credits.

The Windows Reader stores pages and shared images locally and checks for revisions. Click the status line for pending pages and failures. **Settings → Storage** shows disk usage and lets you compact the database. Closing the main window keeps the app in the tray. Choose **Exit** from the tray menu before backing up `%LOCALAPPDATA%\dmlive Checker`.

## Software updates

Open **Settings → About → Check for updates**. Automatic software checks use GitHub’s latest stable release at startup and daily. Turn them off in About on Windows or Settings on the desktop edition.

- **Update** downloads the Windows MSI for your architecture, checks it against the release checksum and asks before closing the app. On macOS and Linux it opens the release for manual installation.
- **Skip this version** suppresses automatic reminders for that release. A manual check still finds it.
- **Later** defers the prompt until the next check.

## Privacy and credits

The collection comparison runs locally. Network requests go to the wiki, selected download hosts and GitHub for software updates. Settings and logs can contain local paths and URLs. Remove private details before sharing a report.

This is an independent project. Wiki articles, photos and recording credits belong to their respective contributors. No recordings are bundled with the app.

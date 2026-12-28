# dmlive Checker

Compare your collection with the [DM Live wiki](https://dmlive.wiki/), find missing sources and download the recordings you choose. Keep different sources of a show together without renaming the original packages.

**[Download the latest release](https://github.com/zzed101/dmlive-Checker/releases/latest)** · [Windows guide](Readme.txt) · [Build from source](BUILD.md) · [Report a problem](https://github.com/zzed101/dmlive-Checker/issues)

## Install

Open **Assets** on the release page and choose one installer. The source archives are for developers.

| System | File to choose | Installation |
| --- | --- | --- |
| Windows 10 or 11, most Intel and AMD PCs | `Windows-x64.msi` | Run the installer and open dmlive Checker from Start. |
| Windows on ARM | `Windows-arm64.msi` | Use the native ARM64 installer. |
| 32-bit Windows 10 | `Windows-x86.msi` | Choose this for a 32-bit operating system. |
| macOS on Apple silicon or Intel | `macOS-universal.pkg` | Run the package, then open the app in Applications. |
| Debian or Ubuntu with Python 3.10+ | `_all.deb` | From the download directory, run `sudo apt install ./dmlive-checker_*_all.deb`. |

These installers are unsigned. Windows or macOS may display a publisher warning or block installation. The release includes `SHA256SUMS.txt` for checking file integrity. To upgrade from a portable Windows copy, **Exit** from the tray first. After installation, save Settings once to refresh the sign-in path.

### Which features are available?

**Windows** has the full native application, including the offline Reader, advanced filters, customizable columns, resumable downloads, automatic tour folder detection, folder naming patterns and tray notifications.

**macOS and Linux** have a smaller desktop edition. It checks the wiki at launch and hourly, searches and filters the collection, downloads selected packages in sequence, verifies extractions and organizes files by tour and concert. Assign tours manually in Settings. It opens pages in your browser and uses a separate settings file. The Windows-only features above are not included.

## First check

1. Choose the top folder of your collection. The scan includes its subfolders. An empty folder works too.
2. On Windows, choose **Save & scan**. The first check also caches articles and illustrations for offline reading. This can take time and use substantial bandwidth. Click the status line to see progress.
3. Choose **Missing**, search for a date or venue and select the sources you want. Click **Download**. A catalogue check never downloads recording ZIPs automatically.
4. Use **Rescan folder** after adding or moving files outside the app. **Check now** also refreshes the wiki catalogue.

The checker recognizes a ZIP by its original filename. For an extracted copy, keep the same name without `.zip` on the containing folder. **ZIP** and **Folder** can both match a recording. A match tells you a copy exists. It does not verify the audio or video inside.

## Find a particular recording

On Windows, try **Missing → Filters → Audience** and select a tour. Type a city in the search bar. The choices adapt to the results. Collapsing the filter panel keeps the selection active.

Right-click a heading to choose columns. Drag headings to reorder, drag dividers to resize and click a heading to sort. Your layout is saved separately for Recordings and Downloads.

- **File format** and **Codec** describe the distributed files. **Source format** describes the original medium when known. **Quality** summarizes available resolution or bitrate information.
- **No tour** covers standalone releases such as demo tapes. **Unknown** means there was insufficient information to assign a tour.
- **Zipped size** uses the wiki listing. An extracted folder provides the local unzipped size when available. Treat estimates as guides.

## Download and extract

By default the ZIP stays intact. Enable **Extract downloads** for automatic extraction. This also makes **Delete ZIP after extraction** available. Deletion is off by default. When enabled, the app reads the finished files back and compares every file’s size and CRC-32 with the archive before removing it. Failed verification leaves the ZIP in place.

On Windows, set the number of simultaneous files and connections on **Downloads**. Pause and resume there. Resuming from a partial file requires server support. Settings for new jobs do not silently change queued destinations. **Add link…** accepts a wiki source page or a direct ZIP URL. Only queue files you have permission to download.

## Organize by tour and concert

Open **Settings → Manage tour folders…** on Windows. Review the suggested matches or double-click a tour to assign an existing subfolder. Enable **Automatically move release to tour folder** to use those assignments for new downloads. Unassigned tours use the recording folder.

**Use concert folders** groups sources by show. It works independently or inside assigned tours. The ZIP goes into its final location before extraction. For example, two Rose Bowl sources can share the folder `1988-06-18 Rose Bowl, Pasadena, CA, USA`.

On Windows, **Folder naming…** previews your own pattern. Try `[%date%] %CITY%{, %state%} - %venue%` for a bracketed date and uppercase city. Braces omit a segment when its field is empty.

**Already have recordings?** Pause downloads, then choose **Settings → Review moves…** on Windows or **Review moves…** in the desktop edition. Compare the current and proposed paths. Only **Move all…** followed by confirmation changes files. The app skips duplicates and does not replace existing items. Confirmed moves take effect immediately, even if you later cancel Settings. Empty parent folders stay in place.

## Read the wiki offline on Windows

Right-click a recording and choose **Read recording info** for that source or **Read concert info** for its parent show. Switch between pages, browse the gallery, zoom with the wheel and drag to pan. Save a picture, export all images or save the article as Markdown. Open the original page for embedded media and full credits.

The Reader stores pages and shared images locally and checks for revisions. Click the status line for pending pages and failures. **Settings → Storage** shows disk usage and lets you compact the database. Closing the main window keeps the app in the tray. Choose **Exit** from the tray menu before backing up `%LOCALAPPDATA%\dmlive Checker`.

## Software updates and privacy

Open **Settings → About → Check for updates** on Windows or **About** on macOS and Linux. Automatic software checks use GitHub’s latest stable release at startup and daily. Turn them off in About on Windows or Settings on the desktop edition.

- **Update** downloads the Windows MSI for your architecture, checks it against the release checksum and asks before closing the app. On macOS and Linux it opens the release for manual installation.
- **Skip this version** suppresses automatic reminders for that release. A manual check still finds it.
- **Later** defers the prompt until the next check.

The collection comparison runs locally. Network requests go to the wiki, selected download hosts and GitHub for software updates. Settings and logs can contain local paths and URLs. Remove private details before sharing a report.

This is an independent project. Wiki articles, photos and recording credits belong to their respective contributors. No recordings are bundled with the app.

# dmlive Checker user guide

[Install the app](README.md#installation) · [Release history](https://github.com/zzed101/dmlive-Checker/releases) · [Developer guide](BUILD.md)

| I want to… | Start here |
| --- | --- |
| Check an existing collection or fix a missing match | [Matching](#matching) |
| Compare sources or understand the columns | [Recordings](#recordings) |
| Retry a stalled download or change connection limits | [Downloads](#downloads) |
| Extract ZIPs I already have | [Extraction](#extraction) |
| Set up tour folders or move existing releases | [Organization](#organization) |
| Save source notes and images for offline use | [Reader](#reader) |
| Find the app data, back it up or report a problem | [Storage and diagnostics](#storage-and-diagnostics) |
| Update the app or deploy the Windows installer | [Updates and installation options](#updates-and-installation-options) |

## Matching

Set **Settings → Recording folder** to the folder that contains your whole collection. For a collection divided by artist, tour and concert, choose the common parent. Save the setting. The first check builds the wiki index and scans the folder. You can start with an empty folder.

**Check now** refreshes the list of ZIP links from DM Live and compares it with your files. **Rescan folder** checks the files against the existing index. Use it after copying, extracting or renaming files in Explorer, Finder or your file manager. A rescan alone cannot discover new releases on the wiki.

### What counts as a match?

Each distinct ZIP filename is a package. A single wiki source can offer several packages, such as a 16-bit version and a 24-bit version. **S5** means Source 5 on the concert page. It says nothing about quality or whether you already have another edition.

For example, the following two paths match the same release. The intermediate folders are up to you.

```text
Memento Mori/Cologne/dm2024-04-08.stl.DPA4061.0.flac2496.zip
Memento Mori/Cologne/dm2024-04-08.stl.DPA4061.0.flac2496/
```

Keep the original ZIP name. For an extracted copy, remove only the final `.zip` from the directory name. Preserve capitalization, especially on Linux. A folder named only after the concert cannot identify which source and edition it contains. Keep a separate package folder inside it.

The index covers ZIPs linked from the wiki’s download host. A page with no qualifying ZIP may have no row. A local match checks names and file presence. It does **not** prove that an archive is intact, that all tracks are present or that a replacement ZIP with the same name is identical.

### A recording I own shows as missing

1. Open **Settings** and check the folder. Reconnect any external drive or network share. Wait for the operating system to mount it.
2. Compare the **ZIP package** column with the local name. Check the source, spelling, revision suffix and quality tag. Look for an extra `(1)` or a second extension hidden by the file manager.
3. Check that the ZIP is nonempty or the extracted files are inside a correctly named folder. Avoid symbolic links and Windows junctions. Keep partial downloads in their work folders.
4. Choose **Rescan folder**. Click the status line if a folder could not be read. Use **Check now** if the release itself is missing from the list.

## Recordings

The menu left of the search box filters by status. Click a heading to sort, then click again to reverse the order.

| Status | Meaning |
| --- | --- |
| Missing | A matching local copy has not been found. Check **In queue** before starting another transfer. |
| ZIP | A matching archive exists. |
| Folder | A matching extracted directory exists. |
| Folder + ZIP | Both copies exist. The package appears in both the ZIP and Folder views. |
| On disk | Includes packages found in either form. |
| In queue | The package is in the download queue. Check **Downloads** for its current state. |
| New | An unread release flag. It can coexist with a local copy. **Mark all seen** clears the flags without changing files. |

### Search, filters and layout

Start with **All packages** and search for a date, venue or part of a filename. Open **Filters** to narrow the result. For example, choose **Audience** and **24 bit / 96 kHz** to compare available high-resolution audience releases. The choices depend on the other active filters. Collapsing the panel leaves them applied. **Clear filters** leaves the status menu and search text alone. Reset all three if a row seems to have disappeared.

Right-click a heading to choose columns. Drag a heading to move it or a divider to resize it. **Fit columns to window** returns to automatic sizing. **Restore default columns** also resets visibility and order. The Recordings and Downloads tabs have separate layouts.

| Column | How to read it |
| --- | --- |
| Tour | The tour associated with the artist and date. **No tour** covers standalone releases. **Unknown** means there was insufficient information. |
| Recording type | How the recording was made, for example Audience, Soundboard, Matrix or Pro-shot. A taper’s name is not a recording type. |
| Source format | The documented or identifiable source medium. **Tape** leaves the tape type open. A cassette copy does not establish that the master was a cassette. |
| File format and Codec | The file or container and its encoding. An MKV can contain H.265 video. A FLAC file can show FLAC in both columns. |
| Quality | A release specification such as sample rate and bit depth, bitrate or video resolution. It does not rate the sound or picture. |
| Zipped size | Windows uses the wiki listing for that package. macOS and Linux use a known completed transfer size. |
| Unzipped size | Uses the extracted folder when available, including local changes. Otherwise the app can total the uncompressed entries in a local ZIP. On macOS and Linux, show the column to start that check. |

Windows can fill gaps from cached wiki articles and categories. macOS and Linux rely more on package names. An unknown value can be correct even if another edition has a known value. For lineage or taper details, use **Read recording info**.

## Downloads

Select one or more rows and click **Download**. **Add link…** accepts a direct DM Live ZIP URL. For a wiki page, choose the source you want. On macOS and Linux the page must already be indexed. Only download material you have permission to use.

### Connection limits

**Parallel files** controls how many jobs can run together. **Connections per file** is the upper limit for each job. Start with one file and two connections. Try two files with two connections if downloads are stable. Five of each allows up to 25 connections. There is no confirmed safe limit for the server. Smaller files and servers without suitable range support can use fewer connections.

If transfers stall, set both values to one and pause and resume the affected jobs. Lowering the file limit lets active jobs finish. Repeated retries during a server cooldown can delay recovery.

### Pause, retry and remove

- **Resume all** resumes paused jobs and retries failed ones. To retry just one job, select it and use its resume or retry action.
- Temporary network failures can trigger up to four retries with increasing delays. Windows also reduces the number of connections. A server may request a longer wait.
- On Windows, keep the `.dmlive-….work` folders while a job is unfinished. The app can reuse verified ranges when the server supports them and the file identifier still matches. If it changes, the download starts over.
- On macOS and Linux you can pause and resume in the same session. After quitting, unfinished transfers restart from the saved queue.
- **Remove** discards a job and can discard partial data. **Clear finished** clears history and leaves completed files in place.

If a download fails during extraction, check for the finished ZIP before downloading it again. Inspect the error, available disk space and destination folder. For an unfinished job, **Keep ZIP only** lets you retry without automatic extraction.

## Extraction

Choose the action that matches the files you have.

| Goal | Action | ZIP handling |
| --- | --- | --- |
| Extract future downloads | Enable **Settings → Extract downloads** or **Auto-extract ZIPs** on Downloads. | Keeps the ZIP unless deletion is enabled. |
| Extract completed jobs and keep their ZIPs | Select completed rows on **Downloads**, right-click and choose **Extract saved ZIPs and keep originals**. | Always keeps the originals. |
| Extract ZIPs anywhere in your collection | **Recordings → Find and extract ZIPs…** | Uses the deletion setting shown in the review. |

### Scan the whole collection

1. Check **Settings → Recording folder**. To keep all archives, leave **Delete ZIP after extraction** off. That option is available when **Extract downloads** is on. You can run a manual scan with automatic extraction off.
2. Choose **Find and extract ZIPs…** on **Recordings**. It scans the configured folder and its subfolders regardless of the current selection, search, filters or download history. It does not ask for a different folder.
3. Review the current and proposed folders. Ctrl-click individual rows on Windows or Linux, Command-click on macOS, or Shift-click a range. **Extract selected** processes only the selection. **Extract all** includes every eligible row.
4. Check the count and ZIP policy in the confirmation. Each ZIP extracts into a sibling folder named after the archive. **Stop after ZIP** finishes the current archive before stopping. Completed work stays in place. You can minimize the extraction window and browse the library or Reader. Choose **Find and extract ZIPs…** again to return to the same window. Finish or stop the batch before exiting or changing collection settings.

> [!WARNING]
> The scan can include ZIPs that have no wiki entry, including unrelated backups inside the recording folder. Review the list before choosing **Extract all**. With deletion enabled, the app reads the extracted files back and checks sizes and CRC-32 values against the ZIP before removing it. Verification failure leaves the ZIP in place.

### Reading the percentages

- **File** tracks bytes written for the current file. During verification it tracks bytes read back.
- **ZIP** counts uncompressed bytes across all files in that archive. With deletion enabled, extraction covers the first half and verification the second.
- **Selection** gives every selected ZIP equal weight. Halfway through the second of four ZIPs, the batch is 37% complete after rounding down. This is progress through the work list, not a time estimate. Check the final issue count for failed items.

If the output folder already exists, the scan skips it, even if it is empty or incomplete. Inspect that folder before moving it aside. The app skips work folders and links and protects queued downloads. If an archive changed after review, scan again. A corrupt ZIP, an unsafe path or an unsupported archive can still fail during extraction.

## Organization

### Route new downloads

1. Open **Settings → Manage tour folders…**. Check suggested matches. Use **Find folders** to search again or **Clear all** to begin manually.
2. Double-click a tour or choose **Choose folder…**. Select a subfolder inside your recording folder. **Clear** removes the assignment and leaves the directory in place. Changes made in the system folder picker itself take effect immediately.
3. Choose **Apply**. Enable **Automatically move release to tour folder** to use those assignments for new jobs.
4. Optionally enable **Use concert folders**, then **Save**. A concert folder groups editions and sources from the same show. Each ZIP keeps its own name and extraction folder.

Unassigned tours fall back to the recording folder for new downloads. Concert folders can also work without tour routing. A release without a usable concert date and title keeps its usual destination. Correct missing assigned folders before queueing new releases. Existing jobs can retain their original destinations.

### Folder naming

Open **Folder naming…** beside **Use concert folders**. The default `%date% %show%` keeps the venue and location as listed, without the source number. Use `%venue%`, `%city%`, `%state%` and `%country%` to rearrange individual fields.

```text
[%date%] %CITY%{, %state%} - %venue%
```

This produces `[1988-06-18] PASADENA, CA - Rose Bowl` for the Rose Bowl show. Uppercase field names produce uppercase text. Braces drop the entire optional group when a value is missing. Keep `%date%` outside braces. If commas in the venue or location cause a field to split incorrectly, use `%show%`. Check the preview and save the pattern.

### Move existing recordings

Changing folder settings does not rearrange your files. Finish active downloads, save any change of collection and wait for the scan to finish. Enable tour or concert folders, then open **Settings → Review moves…**.

Compare current and proposed paths. Check **By date** matches carefully. Older names may only identify the artist and date. Ambiguous matches, duplicates, occupied destinations and jobs in progress can be skipped. ZIPs and extracted folders are separate items. Select both if you want to keep them together.

**Move selected** moves just the chosen rows. **Move all** includes every eligible row. Confirmed moves happen immediately. Canceling Settings afterwards does not undo them. The app rescans the collection. Empty parent folders can remain.

## Reader

Right-click a single recording. **Read recording info** opens the source article. **Read concert info** opens its parent event when one exists. Use the corresponding **Open** actions for the website, including embedded players and downloads.

Click an image to enlarge it. Use the mouse wheel to zoom and drag with the left button held to pan. **Save** lets you export the current image, the gallery as a ZIP or individual files, or the article as Markdown. Zooming does not change the saved image.

### Prepare for offline use

**Windows** starts saving source and concert pages and supported images after a successful index check. Leave the app running in the tray during the first sync. Later checks compare revisions and retry incomplete pages. Click the status line for progress and errors. **Pending** indicates a page or image still needs work. **Unavailable** can indicate a missing or invalid wiki page.

**macOS and Linux** sync indexed source and concert articles after a successful wiki check. Leave the app running during the first sync. Click the status line to see the number of pages ready and the first 100 issues. Later checks compare revisions, fetch changed pages and retry missing images. The Reader uses the existing SQLite cache. It saves up to 60 supported wiki images per article, up to 5 MiB each. Use **Refresh** to request a current copy. The cache excludes embedded audio, video and release ZIPs.

## Storage and diagnostics

**Settings → Storage** shows Reader storage information. The cache is separate from the recording folder. Exit the app before copying its data folder for a backup.

| Platform | Default app data folder |
| --- | --- |
| Windows | `%LOCALAPPDATA%\dmlive Checker` |
| macOS | `~/Library/Application Support/dmlive Checker` |
| Linux | `~/.local/share/dmlive Checker` |

On Windows, the Reader database is `wiki\reader.sqlite3`. It reuses free space. **Compact database** can return unused space to Windows and may temporarily need about twice the database size in free space.

For [bug reports](https://github.com/zzed101/dmlive-Checker/issues), include the version from **Settings → About**, operating system, affected package name, action and exact error. Reports and screenshots can contain personal paths and URLs. Remove private details before posting.

## Updates and installation options

**Settings → About → Check for updates** checks stable GitHub releases. Automatic checks run at startup and daily when enabled. **Later** defers the prompt. **Skip this version** suppresses automatic reminders for that release. A manual check can still find it.

On Windows, **Update** downloads the matching MSI and checks it against the release checksum. The tray icon’s **Exit** command closes the running copy. Closing the main window alone can leave it in the tray. On macOS and Linux, **Update** opens the release page. Quit the app and install the new package.

The Windows MSI installs for the current account and adds a Start menu entry. The optional desktop shortcut is off on a fresh install. For managed deployments, use the public MSI property `DESKTOPSHORTCUT=1` to create the shortcut or `DESKTOPSHORTCUT=0` to omit it. Standard interactive installs use the checkbox.

The macOS package installs in Applications. Drag the installed app to the Dock if you want a shortcut. On Linux, use the applications menu or your desktop environment’s **Add to Favorites** action. If your Debian or Ubuntu file manager does not offer a package installer, open a terminal in the folder containing the downloaded package and run the following, substituting the downloaded version.

```sh
sudo apt install ./dmlive-checker_2.16.0_all.deb
```

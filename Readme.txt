dmlive Checker 2.15.0   |   Windows x64, x86 and ARM64
=====================================

Getting started
---------------
Install the MSI for your processor and open dmlive Checker from Start.
The installers are unsigned. Download them from the project's Releases page.

1. Choose the top folder of your collection. An empty folder works too.
2. Review the option to start at Windows sign-in. Choose Save & scan.
   The first check also downloads wiki pages and images for offline use.
   It can take time and use substantial bandwidth and disk space.
3. On Recordings, choose Missing to find gaps. Select the recordings you
   want and click Download. Only ZIPs you queue will be downloaded.
4. Click the tray icon to reopen the window. Closing or minimizing hides
   it. Right-click the icon and choose Exit to quit.

The checker runs every 60 minutes by default. Change the interval in
Settings or press F5 to check now. Rescan folder checks local files only.
Click the status line to open Collection status. This resizable window
shows the last check, local counts and live Reader progress. Copy report
includes your local paths. Review them before sharing the text.

To upgrade a portable copy, choose Exit from its tray menu, run the MSI
and open the installed copy. Save Settings again to update the sign-in path.
Your existing settings, index, queue and Reader data carry over.
A second launch brings the running copy to the front.

Buttons with an ellipsis open another step where you choose or enter
information. Settings, About, Storage, and viewing actions have no ellipsis.

Settings > Theme previews System, Light or Dark. Choose Save to keep the
preview or Cancel to revert it. Settings > About shows the version and
links to the DM Live wiki and GitHub. Check for updates looks for a newer
stable GitHub release. Update downloads and verifies the matching MSI.
Skip this version suppresses automatic reminders for that release only.
Later defers the prompt to the next startup or daily check.
 Open the app data folder from Settings > Storage.

Tour and concert folders
------------------------
Open Settings > Manage tour folders next to the recording folder. The first
search suggests existing subfolders by tour name, year, common abbreviations
and the releases inside. Review the suggestions. Ambiguous matches are left
open. For a manual start, click Clear all.

Double-click a tour or click Choose folder. In the Explorer window, press
Ctrl+L to paste a path, or use New folder, Rename and Delete. Select a
subfolder inside your recording folder. Windows controls the native picker
colors and may use your system theme. File changes in Explorer take effect
immediately. Clear only removes the assignment. Find folders searches again.
The No tour row can point to a folder for demos and standalone releases.

Click Apply, then enable Automatically move release to tour folder if you
want new downloads sorted. Click Save in Settings to keep the changes.
Cancel in Settings discards the draft, including folder assignments.

Turn on Use concert folders to keep all sources and versions of a show
together. For example, two releases from the Rose Bowl share this folder
inside the assigned tour folder.

    1988-06-18 Rose Bowl, Pasadena, CA, USA

Choose Folder naming beside Use concert folders to edit the pattern.
The default is %date% %show%. Try [%date%] %CITY%{, %state%} - %venue%
for a bracketed date and an uppercase city. Braces hide the enclosed
text when a field is missing. Keep %date% outside braces. Use %show%
for the original venue and location when wiki punctuation is ambiguous.
Apply returns to Settings. Save commits the pattern for new downloads.

The checker uses the wiki date and venue without the source number. It
keeps partial dates such as 2009-04-xx. Without an automatic tour assignment,
concert folders go directly inside the recording folder. Downloads without
a dated source page, including demos, keep their usual destination.

The checker puts the completed ZIP in its assigned folder before extracting
it there. Keeping the ZIP is the default. Queued and paused jobs keep their destinations.
Unknown or unassigned tours use the recording folder. If an assigned folder
goes missing, correct the assignment before adding a new download. To
organize existing recordings, use Settings > Review moves. Pause active
downloads first. Use Ctrl+click for individual rows, Shift+click for a
range, or Ctrl+A for all rows. Choose Move selected and check the count
before confirming. Move all includes every eligible row. Unselected items
stay in the list for the next batch.
Duplicates, links and unfinished transfers are skipped. A move takes
effect immediately, even if you later cancel Settings. Empty parent
folders are left in place. The checker rescans after the move.

Right-click a mapped recording and choose Open tour folder to inspect the
destination even when automatic moves are off. Keep destinations inside
the recording folder and avoid junctions and symbolic links. Switching
collections clears the previous folder assignments when you save.

Reading DM Live pages
---------------------
Right-click a single recording. Read recording info opens the exact
source page. Read concert info opens the parent event. Switch between
the two tabs without losing your place. The concert actions are disabled
for entries without a numbered source subpage. Open recording page and
Open concert page use your default browser. The Forced To Mode festival
sources share an artist overview. For these entries, choose Read artist
info or Open artist page.

Use On this page to jump to notes, set lists or recording details. The
available sections follow each article. Select text to copy a passage or
choose Copy Markdown for the article text and a link to DM Live. The reader
skips player instructions, embedded videos and download controls. Choose
Open in browser to use the original page.

When a page includes supported images, the gallery appears beside the
article. Use Previous and Next to browse. Click a picture to enlarge it.
Click again or press Escape to return to the article. Escape from the
article closes the reader. Captions and credits appear when available.
Use the wheel over the image to zoom from fit to 16 times the fitted size.
Hold the left mouse button and drag to pan. A click switches between the
two views without resetting the zoom. Scroll back out to fit the image.

Choose Save or right-click the image for these options.

- Save image writes the encoded image, independent of the current zoom.
- Save all images as ZIP puts the current article's gallery in one archive.
- Save all images to folder writes separate files in gallery order and
  adds a number if a filename already exists.
- Save Markdown writes the article text and source link to a UTF-8 .md file.

Offline reader
--------------
After a successful check, the Reader saves source and concert pages in

    %LOCALAPPDATA%\dmlive Checker\wiki\reader.sqlite3

You can keep browsing during the initial sync. Leave the app in the tray
to let it finish. A page may need a connection until its images are saved.
Later checks compare revisions and retry incomplete pages. Refresh checks
the current page. If the check fails, the saved copy stays available.

Pending pages could not be saved or verified and are retried on the next
successful check. Unavailable means the wiki returned a missing or invalid
page. Collection status lists up to 100 affected pages with reasons.

The database compresses article text, shares identical images and reuses
free space automatically. Older loose Reader files are imported in batches
and removed only after verification. An interrupted import resumes at the
next launch. Back up the data folder before reverting to an older version.

Settings > Storage shows the page and image counts, database size and
reusable space. Compact database removes unused images and returns space
to Windows. It may temporarily need about twice the database size in free
space. Quit from the tray before copying the database for a backup.

The reader saves wiki illustrations in JPEG, PNG, GIF or BMP format.
It uses a thumbnail when the original exceeds its limits or is unavailable.
Embedded audio, video, external sites and recording ZIPs are excluded.
The reader cache is separate from the collection and download queue.

Browsing recordings
-------------------
Choose ZIP or Folder to show local archives or extracted recordings.
A recording with both copies appears in both views. On disk combines them.

Click Filters to choose a tour, recording type, file format, codec, source
format, quality or ZIP size. Size ranges use the wiki's published size.
The choices adapt to your search, status and other filters. For example,
choose Missing, Memento Mori, FLAC and Audience, then search for a venue.

Collapse Filters to keep the results and free up space. Clear filters
leaves the search and status alone. Filters reset when the program exits.

Right-click any column heading to show or hide columns on that tab.
Drag headings to reorder them and drag a divider to resize. Keep at least
one column visible. Fit columns to window resumes automatic sizing.
Restore default columns resets visibility, order and widths. The app
saves the two layouts in columns.txt alongside state.xml. Hidden fields
are still searchable. Click a Recordings heading to sort, then click
again to reverse the order.

The checker matches artist and date from each ZIP name to a local list
of DM Live tour dates. It looks for source tags and recording equipment
in either order. No tour identifies standalone releases such as demo
tapes or compilations. Unknown means the tour could not be established.
A named video provider can suggest Pro-shot. An audio file
from the same provider may have a different recording type.

Technical columns
-----------------
Right-click a Recordings heading to enable Codec, Source format, Quality,
Zipped size or Unzipped size. Existing layouts keep their visible fields.
You can search technical values even while their columns are hidden.

File format describes the distributed file or container, such as MKV.
Codec identifies the primary encoding, such as H.265. FLAC and MP3 can
appear in both. The largest recognized media file in a local ZIP or
extracted folder supplies the file extension for mixed packages.

Source format summarizes the earliest identifiable medium in the wiki
lineage. A cassette may be a surviving copy. Digital groups file-based
recordings. Where the source explicitly documents WAV, the tooltip and
search retain it. Identified MP3 and AAC sources keep their own labels.
Tape means the original tape type is unresolved. A later cassette copy
alone cannot identify the master. Reel-to-reel and Cassette can include
a documented track count or a multitrack label. Later tape copies do
not inherit the track layout of an earlier master. Search for multitrack
to include numbered sources such as 24-track. Two-track reels remain
separate. Multiple sources identifies a matrix. Quality summarizes the release
tag or published specifications. It does not rate fidelity.

Zipped size uses the wiki listing for that specific package, including
the original precision and units. Unzipped size counts all files in the
extracted folder, including nested folders and changes since extraction.
If no complete folder is available, the app reads the uncompressed
total from a local ZIP directory. Hover over the row to see the origin
and byte count. A dash means no size was available. No recording needs
to be downloaded for these columns.
Background scans use cached pages and refresh after Reader sync.

Recording type
--------------
For ambiguous names the checker uses DM Live source-page categories
and documented exceptions. After an online index check it refreshes
missing or outdated categories in the background. Results are cached
for 30 days in sources-v1.txt next to state.xml. If the lookup fails,
the last cached result or offline classification remains available.
A tooltip identifies recording types taken from the wiki. Unresolved
recording types stay Unknown. Recording type is independent of the file extension.

Collection matching
-------------------
The checker pages through DM Live's public MediaWiki external-link index
for main-namespace HTTPS links under media.dmlive.wiki/downloads/. It uses
distinct ZIP filenames. S1, S2, etc. mean Source 1, Source 2, and so on.
A single page can have several formats. Links elsewhere or releases without
a ZIP name are outside this index. A change to the contents of a ZIP that
keeps its name is invisible to filename-based matching.

For example, either of these matches a package named dm-show.flac1644.zip

    D:\Concerts\1980s\London\dm-show.flac1644\
    D:\Concerts\Zips\Tour A\dm-show.flac1644.zip

The folder scan includes all ordinary subfolders, ignoring case. You may move
packages within the chosen folder. Keep the final directory name identical
to the ZIP name without .zip. A nonempty ZIP also counts. The scanner
uses filenames and file sizes. It skips junctions and symlinks.
Partial downloads stay in a private staging folder.
An incomplete scan defers missing alerts. If the wiki fails to respond,
the previous index remains available. Click the status line for details.

The first complete check reports missing packages in one summary.
Later checks notify you of new ZIP names and newly missing copies.
An unchanged missing package does not generate repeated alerts. Use
"Mark all seen" or the recording context menu to clear new flags.
Windows notification settings and Do Not Disturb can silence tray alerts.

Downloads
---------
Use Ctrl or Shift to select several recordings. Open page goes to the wiki.
Use Add link to paste a direct HTTPS .zip URL or a DM Live recording page.
A source page lets you select from its ZIP links. Only add trusted links
to files you are authorized to download. A queue entry keeps the destination
that was selected when it was added. Existing files are left untouched.

Parallel files and Connections per file each range from 1 to 5.
Start with 1 file and 2 connections. Try 2 x 2 on stable connections or
1 x 1 if downloads stall. The server may limit traffic below 5 x 5.
The monitor shows progress, speed, ETA and error details. Click the line
below the list for full details about a selected job. Pause before removal.
Remove discards the job and its partial data. Clear finished only clears
history. Resume all restarts paused and failed transfers.

Range-capable servers with a strong ETag or Last-Modified date support
persistent partial transfers. Completed spans are checkpointed every four
seconds and on pause. If the validator changes the transfer restarts.
Servers lacking these features use one stream and start over on resume.
A timeout triggers up to four retries with fewer connections. Leave .work
folders in place so Retry can reuse partial downloads.
Exit preserves queued work for next launch. Explicitly paused jobs stay
paused. A lower parallel-file limit takes effect as running jobs finish.

Auto-extract is off by default. It applies to queued, paused, retried and
active transfers until extraction starts. Right-click a waiting or paused
job to override the setting or restore the default. Completed ZIPs stay
untouched. To extract them, select their rows on Downloads and right-click
Extract saved ZIPs and keep originals. The app checks ZIP structure
before publishing the file. Extraction checks each file's size and CRC-32
in a staging directory. A matching top-level folder is not repeated.
On Recordings, choose Find and extract ZIPs. Pick any folder to search
it and its subfolders without changing your recording folder. Review the
list and extract selected items or all eligible ZIPs beside the originals.
This includes unrelated archives. Check the deletion setting before you
confirm.

Delete ZIP after extraction is off by default. When you select it before
queueing a release, the checker reads the extracted files back and compares
each size and CRC-32 to the archive. A failed check leaves the ZIP in place.
If extraction is refused or fails, inspect the ZIP
and the error. To finish without extraction, choose Keep ZIP only and Retry.
A ZIP saved without extraction has not undergone a full file-by-file CRC test.

Network and diagnostics
-----------------------
The checker uses HTTPS and honors system proxy settings. Click the status
line for scan details. For a failed transfer, select the job and click
the line below the Downloads list.

The app records failures in

    %LOCALAPPDATA%\dmlive Checker\diagnostics.log

It keeps one previous log and rotates it after 512 KiB. Request logs omit
URL queries and fragments. File paths and parts of URLs can still be
private. Review excerpts before sharing them. Older logs may include
complete URLs.

Shortcuts
---------
F5       Refresh the wiki and local index
Ctrl+F   Search by date, venue, source or filename
Ctrl+L   Add link
Ctrl+C   Copy selected recording links
Esc      Clear focused search or hide the window

Storage and removal
-------------------
Settings, the index, queued URLs and the previous state are stored in
%LOCALAPPDATA%\dmlive Checker\state.xml and state.xml.bak. Treat this
folder as private. It can contain full URLs with access tokens. No local
collection listing is sent to DM Live. The startup option writes the
current executable path with /tray to the current user's Windows Run key
(HKCU\Software\Microsoft\Windows\CurrentVersion\Run, value dmliveChecker),
and only when you save the Settings dialog with the option checked.
The app does not add itself to startup at any other time. If you move the
executable, open Settings and save again.

Unchanged saves preserve the previous backup. If state.xml is missing or
damaged, the checker can restore a valid backup. A damaged file is kept
with an .invalid suffix. Back up your collection separately.

To uninstall, disable the sign-in option and save. Remove unwanted partial
jobs, then choose Exit from the tray. Uninstall dmlive Checker from Windows
Settings > Apps. Remove its settings folder separately if desired. Your collection remains in place.

This independent utility uses notes and images from DM Live contributors.

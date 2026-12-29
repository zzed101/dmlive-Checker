<p align="center"><img src="assets/dm-live-logo-check.svg" width="100" alt="dm/live"></p>

# dmlive Checker

Depeche Mode collectors can compare their ZIPs and extracted folders with the [DM Live wiki](https://dmlive.wiki/) and download the sources they’re missing.

![The Recordings tab shows two sources per concert, their local status and the Find and extract ZIPs button. Sample collection.](assets/recordings.png)

**[Download the latest release](https://github.com/zzed101/dmlive-Checker/releases/latest)** · [Windows guide](Readme.txt) · [Report a problem](https://github.com/zzed101/dmlive-Checker/issues)

## First scan

1. Download the installer for your system. On most Windows PCs, choose **Windows-x64.msi**. Run it and open **dmlive Checker** from Start.
2. In **Settings**, choose the folder that holds your collection. The scan includes subfolders. An empty folder works too.
3. Click **Check now**. On **Recordings**, choose **Missing** to see which sources you still need.

<details>
<summary>Install and launch from a terminal</summary>

Run the commands for your system in the folder containing the downloaded installer. These examples use 2.15.0.

**Windows PowerShell** · Replace `x64` with `arm64` for Windows on ARM or `x86` for 32-bit Windows.

```powershell
$msi = Resolve-Path .\dmlive-Checker-2.15.0-Windows-x64.msi
$setup = Start-Process msiexec.exe -ArgumentList "/i `"$msi`"" -Wait -PassThru
if ($setup.ExitCode -eq 0) { Start-Process (Join-Path ([Environment]::GetFolderPath('Programs')) 'dmlive Checker.lnk') }
```

**macOS** · Apple silicon and Intel

```sh
sudo installer -pkg ./dmlive-Checker-2.15.0-macOS-universal.pkg -target / && open -a "dmlive Checker"
```

**Debian or Ubuntu** · Python 3.10 or later

```sh
sudo apt install ./dmlive-checker_2.15.0_all.deb && dmlive-checker
```

</details>

> [!NOTE]
> Installers are unsigned. Windows or macOS may display a warning or block installation. Each release includes `SHA256SUMS.txt`.

## Working with a collection

- **Compare sources.** Filter by tour, recording type or file format. Choose which columns to show.
- **Unpack existing ZIPs.** Under **Recordings → Find and extract ZIPs…**, pick any folder. Review the results and extract selected ZIPs or all eligible ones beside their originals. Your recording folder stays set to its original path.
- **Organize by show.** Assign tour folders, customize concert folder names and review proposed moves before applying them.
- **Resume downloads.** **Resume all** retries failed jobs and continues paused ones. Start with one file and two connections per file.
- **Read offline.** Open concert notes, source details and images from the recording’s context menu. Windows caches pages automatically. macOS and Linux save pages as you open them.

> [!WARNING]
> The ZIP search includes unrelated archives in subfolders. If **Delete ZIP after extraction** is enabled, the app removes each selected ZIP after checking the extracted files against its sizes and CRC-32 values.

<details>
<summary>Platform differences and updates</summary>

| | Windows | macOS and Linux |
| --- | --- | --- |
| Background checks | Runs in the system tray | Keep the app open or minimized |
| After a restart | Reuses partial data when the server supports it | Unfinished files restart when you resume the queue |
| Technical details | Wiki metadata and local files | Package names, completed transfers and local files |
| Settings → About → Check for updates | Verifies the MSI checksum and offers installation | Opens the release page |

</details>

[Build from source](BUILD.md) · [Release history](https://github.com/zzed101/dmlive-Checker/releases)

Independent project. No recordings are bundled. Wiki articles, photos and recording credits belong to their contributors.

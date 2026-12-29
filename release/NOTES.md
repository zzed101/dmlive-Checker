### What's New

**Recordings → Find and extract ZIPs…** now searches any folder you choose, including its subfolders. You can unpack archives on another drive without changing your recording folder or adding them to the download queue.

Review the list, then choose **Extract selected** or **Extract all**. Each archive unpacks beside the ZIP. Existing output folders are skipped.

### Bug Fixes

A queued download no longer hides a ZIP with the same name outside your collection.

> [!WARNING]
> The search includes unrelated ZIPs. **Delete ZIP after extraction** applies to this batch. The app checks file sizes and CRC-32 values before removing an archive.

### Breaking Changes

None. Your settings stay in place. The download history still offers **Extract saved ZIPs and keep originals**.

### Upgrade

Exit the app and download your installer from **Assets**. For Windows x64, run this from the download folder in PowerShell.

```powershell
msiexec.exe /i ".\dmlive-Checker-2.15.0-Windows-x64.msi"
```

[Other platforms and architectures](https://github.com/zzed101/dmlive-Checker#first-scan) · Installers are unsigned.

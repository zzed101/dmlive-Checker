## dmlive Checker 2.16.0

### Collection-wide extraction

Choose **Recordings → Find and extract ZIPs…** to review archives across your recording folder and all its subfolders. The scan starts immediately. Search filters, the selected rows and the Downloads history do not limit it.

Use **Extract selected** for a batch or **Extract all** for every eligible ZIP. Existing output folders are skipped.

> [!WARNING]
> The scan includes ZIPs outside the wiki index. Check the list and the **Delete ZIP after extraction** setting before confirming. With deletion enabled, the app verifies the extracted files before removing each ZIP.

### Installation and updates

Quit the running app first. On Windows, choose **Exit** from the tray icon. Download one installer from **Assets** below. Your recording folder and settings stay in place.

- **Windows** — Most PCs use **Windows-x64.msi**. Choose **arm64** for Windows on ARM or **x86** for 32-bit Windows. Open the MSI, choose the installation folder and optional desktop shortcut, then click **Install**. The Start menu entry is always included.
- **macOS** — Open the universal **.pkg** and follow Installer. Launch the app from Applications.
- **Debian or Ubuntu** — Open the **.deb** in your software installer. Find **dmlive Checker** in the applications menu.

Installers are unsigned. The source archives are for developers.

### Other changes

- The macOS and Linux clients recognize additional microphone labels in audience recording filenames.
- The [user guide](https://github.com/zzed101/dmlive-Checker/blob/v2.16.0/DOCS.md) covers matching, download recovery, extraction, folder naming and offline reading.

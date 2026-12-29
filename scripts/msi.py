"""Build a per-user Windows Installer package with Windows SDK system APIs."""
import ctypes as c
from pathlib import Path
import subprocess
import sys
import shutil
import tomllib
import uuid

MSI = c.WinDLL("msi")
ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["package"]["version"]
APP = "dmlive Checker"
URL = "https://github.com/zzed101/dmlive-Checker"
EXE = "dmliveChecker.exe"


def guid(key):
    return "{" + str(uuid.uuid5(uuid.NAMESPACE_URL, URL + "/" + key)).upper() + "}"


def call(name, *args):
    code = getattr(MSI, "Msi" + name)(*args)
    if code:
        raise OSError(code, name + " " + str(args) + " " + c.FormatError(code))


def handle(name, *args):
    h = c.c_uint()
    call(name, *args, c.byref(h))
    return h.value


def build(exe, arch, output):
    machine, platform = {"x64": (0x8664, "x64"), "x86": (0x14c, "Intel"),
                         "arm64": (0xaa64, "Arm64")}[arch]
    image = exe.read_bytes()
    offset = int.from_bytes(image[60:64], "little")
    if image[offset:offset+6] != b"PE\0\0" + machine.to_bytes(2, "little") or exe.name != EXE:
        raise ValueError(f"Expected {arch} {EXE}")
    output.mkdir(parents=True, exist_ok=True)
    package = output / f"dmlive-Checker-{VERSION}-Windows-{arch}.msi"
    tmp = output.resolve() / ("build-" + uuid.uuid4().hex)
    tmp.mkdir()
    try:
        cab = tmp / "payload.cab"
        subprocess.run(["makecab.exe", "/D", "CompressionType=MSZIP", str(exe.resolve()), str(cab)],
                       cwd=tmp, check=True, timeout=60, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
        check = tmp / "check"
        check.mkdir()
        subprocess.run(["expand.exe", str(cab), str(check / EXE)], check=True, stdout=subprocess.DEVNULL)
        if (check / EXE).read_bytes() != image:
            raise ValueError("Cabinet payload mismatch")
        db = handle("OpenDatabaseW", str(tmp / "setup.msi"), c.c_void_p(3))
        try:
            populate(db, tmp, platform, arch, len(image))
            call("DatabaseCommit", db)
        finally:
            call("CloseHandle", db)
        (tmp / "setup.msi").replace(package)
    finally:
        shutil.rmtree(tmp)
    print(package)


def wizard(table):
    table("TextStyle", "TextStyle FaceName Size Color StyleBits", "s72 l32 i2 I4 I2", "TextStyle",
          [("Body", "Segoe UI", 9, "", 0), ("Title", "Segoe UI", 13, 0x803A58, 1)])
    dialogs, controls, events = [], [], []

    def page(name, title, first, default, cancel, height=208, modal=True):
        nonlocal current
        current = name
        dialogs.append((name, 50, 50, 380, height, 3 if modal else 1,
                        "[ProductName] Setup", first, default, cancel))
        control("Logo", "Icon", 14, 6, 32, 32, "AppIcon", flags=3 | 0x600000)
        control("Heading", "Text", 54, 14, 310, 25, "{&Title}" + title)
        control("Rule", "Line", 0, height-41, 380, 1)

    def control(name, kind, x, y, w, h, text="", next_id="", prop="", flags=3):
        controls.append((current, name, kind, x, y, w, h, flags, prop, text, next_id, ""))

    def button(name, text, x, y, next_id, *actions):
        control(name, "PushButton", x, y, 70, 19, text, next_id)
        for i, (event, arg) in enumerate(actions, 1):
            events.append((current, name, event, arg, "1", i))

    current = ""
    page("SetupDlg", "Install [ProductName] [ProductVersion]", "Path", "Install", "Cancel", 185)
    control("Description", "Text", 18, 43, 344, 17,
            "The app will appear in the Start menu for this Windows account.")
    control("Label", "Text", 18, 67, 344, 14, "Installation folder")
    control("Path", "PathEdit", 18, 82, 266, 19, "", "Browse", "INSTALLDIR")
    button("Browse", "&Browse...", 292, 82, "Desktop", ("[PICKDIR]", "[INSTALLDIR]"), ("SpawnDialog", "FolderDlg"))
    control("Desktop", "CheckBox", 18, 111, 344, 18, "Create a &desktop shortcut", "Install", "DESKTOPSHORTCUT")
    table("CheckBox", "Property Value", "s72 L64", "Property", [("DESKTOPSHORTCUT", "1")])
    button("Install", "&Install", 216, 155, "Cancel", ("SetTargetPath", "INSTALLDIR"), ("EndDialog", "Return"))
    button("Cancel", "Cancel", 292, 155, "Path", ("EndDialog", "Exit"))

    page("FolderDlg", "Choose installation folder", "Drives", "OK", "Cancel", 290)
    control("Drives", "DirectoryCombo", 18, 48, 266, 90, "", "Up", "PICKDIR", 3+131072+262144+524288)
    button("Up", "&Up", 292, 48, "Folders", ("DirectoryListUp", "0"))
    control("Folders", "DirectoryList", 18, 73, 344, 135, "", "Path", "PICKDIR")
    control("Path", "PathEdit", 18, 216, 344, 19, "", "OK", "PICKDIR")
    button("OK", "OK", 216, 260, "Cancel", ("[INSTALLDIR]", "[PICKDIR]"), ("SetTargetPath", "INSTALLDIR"), ("EndDialog", "Return"))
    button("Cancel", "Cancel", 292, 260, "Drives", ("EndDialog", "Return"))

    page("ProgressDlg", "[ProductName] Setup", "Progress", "", "", 140, False)
    control("Info", "Text", 18, 46, 344, 18, "Updating files and shortcuts...")
    control("Progress", "ProgressBar", 18, 70, 344, 12, flags=65537)
    table("EventMapping", "Dialog_ Control_ Event Attribute", "s72 s50 s50 s50",
          "Dialog_ Control_ Event", [("ProgressDlg", "Progress", "SetProgress", "Progress")])
    for name, title, detail in [
        ("FinishDlg", "Setup complete", "[FINISHTEXT]"),
        ("CancelDlg", "Setup canceled", "Setup stopped before it finished."),
        ("ErrorDlg", "Setup failed", "Close dmlive Checker and try again. Choose a folder you can write to.")]:
        page(name, title, "Finish", "Finish", "Finish", 158)
        control("Info", "Text", 18, 46, 344, 65, detail)
        button("Finish", "&Finish", 292, 128, "Finish", ("EndDialog", "Return"))
    table("Dialog", "Dialog HCentering VCentering Width Height Attributes Title Control_First Control_Default Control_Cancel",
          "s72 i2 i2 i2 i2 I4 L128 s50 S50 S50", "Dialog", dialogs)
    table("Control", "Dialog_ Control Type X Y Width Height Attributes Property Text Control_Next Help",
          "s72 s50 s20 i2 i2 i2 i2 I4 S50 L0 S50 L50", "Dialog_ Control", controls)
    table("ControlEvent", "Dialog_ Control_ Event Argument Condition Ordering",
          "s72 s50 s50 l255 S255 I2", "Dialog_ Control_ Event Argument Condition", events)
    table("CustomAction", "Action Type Source Target", "s72 i2 S72 S255", "Action", [
        ("RestoreDesktop", 51, "DESKTOPSHORTCUT", "1"),
        ("ClearDesktop", 51, "DESKTOPSHORTCUT", "[UnsetDesktopShortcut]"),
        ("InstalledText", 51, "FINISHTEXT", "Open dmlive Checker from the Start menu."),
        ("RemovedText", 51, "FINISHTEXT", "dmlive Checker was removed. Your recordings are still in place.")])
    table("InstallUISequence", "Action Condition Sequence", "s72 S255 I2", "Action", [
        ("FindRelatedProducts", "NOT Installed", 25), ("LaunchConditions", "", 100),
        ("AppSearch", "NOT INSTALLDIR", 400),
        ("RestoreDesktop", "PREVDESKTOP AND NOT DESKTOPSHORTCUT", 410),
        ("ClearDesktop", 'DESKTOPSHORTCUT AND NOT (DESKTOPSHORTCUT="1")', 420),
        ("CostInitialize", "", 800), ("FileCost", "", 900),
        ("CostFinalize", "", 1000), ("MigrateFeatureStates", "", 1200),
        ("SetupDlg", "NOT Installed", 1250), ("ProgressDlg", "", 1280), ("ExecuteAction", "", 1300),
        ("InstalledText", 'NOT (REMOVE~="ALL")', 1260), ("RemovedText", 'REMOVE~="ALL"', 1270),
        ("FinishDlg", "", -1), ("CancelDlg", "", -2), ("ErrorDlg", "", -3)])


def populate(db, tmp, platform, arch, size):
    def table(name, columns, types, keys, rows):
        lines = [columns.split(), types.split(), [name] + keys.split()] + list(rows)
        for row in lines[3:]:
            assert len(row) == len(lines[0]), (name, row)
        path = tmp / (name + ".idt")
        path.write_bytes("".join("\t".join(map(str, row)) + "\r\n" for row in lines).encode("ascii"))
        call("DatabaseImportW", db, str(tmp), path.name)

    # Windows Installer renders multi-resolution ICOs. Retain the vector
    # original with the matching Windows resource in the package.
    (tmp / "Binary").mkdir()
    for name, asset in (("LogoSVG", "dm-live-logo-check.svg"), ("AppIcon", "app.ico")):
        shutil.copyfile(ROOT / "assets" / asset, tmp / "Binary" / name)
    # MSI takes the first ICO directory entry even when a larger size is requested.
    icon_path = tmp / "Binary/AppIcon"
    icon = icon_path.read_bytes()
    end = 6 + 16 * int.from_bytes(icon[4:6], "little")
    entries = [icon[i:i+16] for i in range(6, end, 16)]
    entries.sort(key=lambda e: e[0] != 48)
    icon_path.write_bytes(icon[:6] + b"".join(entries) + icon[end:])
    table("Binary", "Name Data", "s72 v0", "Name", [("AppIcon", "AppIcon"), ("LogoSVG", "LogoSVG")])
    wizard(table)
    summary = handle("GetSummaryInformationW", db, None, 20)
    for prop, value in {2: "Installation Database", 3: APP, 4: APP, 7: platform + ";1033",
                        9: "{" + str(uuid.uuid4()).upper() + "}", 14: 500, 15: 10, 18: APP}.items():
        if isinstance(value, int):
            call("SummaryInfoSetPropertyW", summary, prop, 3, value, None, None)
        else:
            call("SummaryInfoSetPropertyW", summary, prop, 30, 0, None, value)
    call("SummaryInfoPersist", summary)
    call("CloseHandle", summary)
    upgrade = guid("family")
    table("Property", "Property Value", "s72 l0", "Property", {
        "ProductCode": guid(arch + "/" + VERSION), "ProductVersion": VERSION,
        "ProductName": APP, "ProductLanguage": 1033, "Manufacturer": APP, "UpgradeCode": upgrade,
        "ARPCOMMENTS": "DM Live recording library and download manager", "ARPURLINFOABOUT": URL,
        "DefaultUIFont": "Body", "ARPNOMODIFY": 1, "SecureCustomProperties": "OLDPRODUCTS;NEWERPRODUCTS;INSTALLDIR;DESKTOPSHORTCUT",
    }.items())
    table("Directory", "Directory Directory_Parent DefaultDir", "s72 S72 l255", "Directory", [
        ("TARGETDIR", "", "SourceDir"), ("LocalAppDataFolder", "TARGETDIR", "."),
        ("ProgramsDir", "LocalAppDataFolder", "Programs"),
        ("INSTALLDIR", "ProgramsDir", "DMLIVE~1|dmlive Checker"),
        ("ProgramMenuFolder", "TARGETDIR", "."), ("DesktopFolder", "TARGETDIR", ".")])
    table("Feature", "Feature Feature_Parent Title Description Display Level Directory_ Attributes",
          "s38 S38 L64 L255 I2 i2 S72 i2", "Feature", [("Main", "", APP, "", 1, 1, "INSTALLDIR", 0)])
    table("Component", "Component ComponentId Directory_ Attributes Condition KeyPath",
          "s72 S38 s72 i2 S255 S72", "Component",
          [("Checker", guid("component/" + arch), "INSTALLDIR", 0 if arch == "x86" else 256, "", EXE),
           ("DesktopLink", guid("desktop/" + arch), "DesktopFolder", 4 if arch == "x86" else 260,
            'DESKTOPSHORTCUT="1"', "DesktopMarker")])
    table("FeatureComponents", "Feature_ Component_", "s38 s72", "Feature_ Component_", [("Main", "Checker"), ("Main", "DesktopLink")])
    table("File", "File Component_ FileName FileSize Version Language Attributes Sequence",
          "s72 s72 l255 i4 S72 S20 I2 i4", "File",
          [(EXE, "Checker", "DMLIVE~1.EXE|" + EXE, size, VERSION + ".0", "1033", 16384, 1)])
    table("Media", "DiskId LastSequence DiskPrompt Cabinet VolumeLabel Source", "i2 i4 L64 S255 S32 S72",
          "DiskId", [(1, 1, "", "#payload.cab", "", "")])
    table("Shortcut", "Shortcut Directory_ Name Component_ Target Arguments Description Hotkey Icon_ IconIndex ShowCmd WkDir",
          "s72 s72 l128 s72 s72 S255 L255 I2 S72 I2 I2 S72", "Shortcut",
          [(name, folder, "DMLIVE~1|" + APP, component, "[#" + EXE + "]", "",
            "Open dmlive Checker", "", "", "", 1, "INSTALLDIR")
           for name, folder, component in [("StartMenu", "ProgramMenuFolder", "Checker"),
                                           ("Desktop", "DesktopFolder", "DesktopLink")]])
    table("Upgrade", "UpgradeCode VersionMin VersionMax Language Attributes Remove ActionProperty",
          "s38 S20 S20 S255 i4 S255 s72", "UpgradeCode VersionMin VersionMax Language Attributes", [
              (upgrade, "", VERSION, "", 1, "", "OLDPRODUCTS"),
              (upgrade, VERSION, "", "", 258, "", "NEWERPRODUCTS")])
    table("LaunchCondition", "Condition Description", "s255 l255", "Condition",
          [("Installed OR NOT NEWERPRODUCTS", "This or a newer version is already installed.")])
    key = r"Software\dmlive Checker\Setup"
    table("Registry", "Registry Root Key Name Value Component_", "s72 i2 l255 L255 L0 s72", "Registry",
          [("Location", 1, key, "Folder", "[INSTALLDIR]", "Checker"),
           ("DesktopMarker", 1, key, "DesktopShortcut", "1", "DesktopLink")])
    table("Signature", "Signature FileName MinVersion MaxVersion MinSize MaxSize MinDate MaxDate Languages",
          "s72 s255 S20 S20 I4 I4 I4 I4 S255", "Signature", [])
    table("RegLocator", "Signature_ Root Key Name Type", "s72 i2 s255 S255 I2", "Signature_",
          [("PreviousFolder", 1, key, "Folder", 2 if arch == "x86" else 18),
           ("PreviousShortcut", 1, key, "DesktopShortcut", 2 if arch == "x86" else 18)])
    table("AppSearch", "Property Signature_", "s72 s72", "Property Signature_", [("INSTALLDIR", "PreviousFolder"), ("PREVDESKTOP", "PreviousShortcut")])
    sequence = {"AppSearch": 400, "RestoreDesktop": 410, "RemoveRegistryValues": 2600, "WriteRegistryValues": 5000, "FindRelatedProducts": 25, "LaunchConditions": 100, "CostInitialize": 800,
                "FileCost": 900, "CostFinalize": 1000, "MigrateFeatureStates": 1200,
                "InstallValidate": 1400, "InstallInitialize": 1500, "RemoveExistingProducts": 1501,
                "ProcessComponents": 1600, "UnpublishFeatures": 1800, "RemoveShortcuts": 3200,
                "RemoveFiles": 3500, "InstallFiles": 4000, "CreateShortcuts": 4500,
                "RegisterUser": 6000, "RegisterProduct": 6100, "PublishFeatures": 6300,
                "PublishProduct": 6400, "InstallFinalize": 6600}
    conditions = {
        "AppSearch": "NOT INSTALLDIR",
        "RestoreDesktop": "UILevel < 5 AND PREVDESKTOP AND NOT DESKTOPSHORTCUT",
        "FindRelatedProducts": "NOT Installed",
        "RemoveExistingProducts": "NOT Installed",
    }
    table("InstallExecuteSequence", "Action Condition Sequence", "s72 S255 I2", "Action",
          [(k, conditions.get(k, ""), v)
           for k, v in sequence.items()])
    view = handle("DatabaseOpenViewW", db, "INSERT INTO \x60_Streams\x60 (\x60Name\x60, \x60Data\x60) VALUES ('payload.cab', ?)")
    record = MSI.MsiCreateRecord(1)
    call("RecordSetStreamW", record, 1, str(tmp / "payload.cab"))
    call("ViewExecute", view, record)
    call("ViewClose", view)
    call("CloseHandle", view)
    call("CloseHandle", record)


if __name__ == "__main__":
    build(Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3]))


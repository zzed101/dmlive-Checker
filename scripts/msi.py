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


def populate(db, tmp, platform, arch, size):
    def table(name, columns, types, keys, rows):
        lines = [columns.split(), types.split(), [name] + keys.split()] + list(rows)
        for row in lines[3:]:
            assert len(row) == len(lines[0]), (name, row)
        path = tmp / (name + ".idt")
        path.write_bytes("".join("\t".join(map(str, row)) + "\r\n" for row in lines).encode("ascii"))
        call("DatabaseImportW", db, str(tmp), path.name)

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
        "ARPNOMODIFY": 1, "SecureCustomProperties": "OLDPRODUCTS;NEWERPRODUCTS",
    }.items())
    table("Directory", "Directory Directory_Parent DefaultDir", "s72 S72 l255", "Directory", [
        ("TARGETDIR", "", "SourceDir"), ("LocalAppDataFolder", "TARGETDIR", "."),
        ("ProgramsDir", "LocalAppDataFolder", "Programs"),
        ("INSTALLDIR", "ProgramsDir", "DMLIVE~1|dmlive Checker"),
        ("ProgramMenuFolder", "TARGETDIR", ".")])
    table("Feature", "Feature Feature_Parent Title Description Display Level Directory_ Attributes",
          "s38 S38 L64 L255 I2 i2 S72 i2", "Feature", [("Main", "", APP, "", 1, 1, "INSTALLDIR", 0)])
    table("Component", "Component ComponentId Directory_ Attributes Condition KeyPath",
          "s72 S38 s72 i2 S255 S72", "Component",
          [("Checker", guid("component/" + arch), "INSTALLDIR", 0 if arch == "x86" else 256, "", EXE)])
    table("FeatureComponents", "Feature_ Component_", "s38 s72", "Feature_ Component_", [("Main", "Checker")])
    table("File", "File Component_ FileName FileSize Version Language Attributes Sequence",
          "s72 s72 l255 i4 S72 S20 I2 i4", "File",
          [(EXE, "Checker", "DMLIVE~1.EXE|" + EXE, size, VERSION + ".0", "1033", 16384, 1)])
    table("Media", "DiskId LastSequence DiskPrompt Cabinet VolumeLabel Source", "i2 i4 L64 S255 S32 S72",
          "DiskId", [(1, 1, "", "#payload.cab", "", "")])
    table("Shortcut", "Shortcut Directory_ Name Component_ Target Arguments Description Hotkey Icon_ IconIndex ShowCmd WkDir",
          "s72 s72 l128 s72 s72 S255 L255 I2 S72 I2 I2 S72", "Shortcut",
          [("StartMenu", "ProgramMenuFolder", "DMLIVE~1|" + APP, "Checker", "[#" + EXE + "]", "",
            "Manage your DM Live recordings", "", "", "", 1, "INSTALLDIR")])
    table("Upgrade", "UpgradeCode VersionMin VersionMax Language Attributes Remove ActionProperty",
          "s38 S20 S20 S255 i4 S255 s72", "UpgradeCode VersionMin VersionMax Language Attributes", [
              (upgrade, "", VERSION, "", 1, "", "OLDPRODUCTS"),
              (upgrade, VERSION, "", "", 258, "", "NEWERPRODUCTS")])
    table("LaunchCondition", "Condition Description", "s255 l255", "Condition",
          [("Installed OR NOT NEWERPRODUCTS", "This or a newer version is already installed.")])
    sequence = {"FindRelatedProducts": 25, "LaunchConditions": 100, "CostInitialize": 800,
                "FileCost": 900, "CostFinalize": 1000, "MigrateFeatureStates": 1200,
                "InstallValidate": 1400, "InstallInitialize": 1500, "RemoveExistingProducts": 1501,
                "ProcessComponents": 1600, "UnpublishFeatures": 1800, "RemoveShortcuts": 3200,
                "RemoveFiles": 3500, "InstallFiles": 4000, "CreateShortcuts": 4500,
                "RegisterUser": 6000, "RegisterProduct": 6100, "PublishFeatures": 6300,
                "PublishProduct": 6400, "InstallFinalize": 6600}
    table("InstallExecuteSequence", "Action Condition Sequence", "s72 S255 I2", "Action",
          [(k, "NOT Installed" if k in ("FindRelatedProducts", "RemoveExistingProducts") else "", v)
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

"""Package the Tk desktop edition on the target OS."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "dist"
OUT.mkdir(exist_ok=True)
VERSION = (ROOT / "release/VERSION").read_text().strip()
NAME = "dmlive Checker"
IDENTIFIER = "com.github.zzed101.dmliveChecker"
FILES = ["release/VERSION", "src/ui/tours.tsv", "assets/mark.png", "assets/dm-live-logo-check.svg"]


def macos(stage):
    app = stage / "dist" / (NAME + ".app")
    pkg = OUT / f"dmlive-Checker-{VERSION}-macOS-universal.pkg"
    resources = stage / "Resources"
    resources.mkdir()
    icon = stage / "Checker.icns"
    subprocess.run(["swift", ROOT / "scripts/logo.swift", ROOT / "assets/dm-live-logo-check.svg", stage], check=True)
    subprocess.run(["iconutil", "-c", "icns", stage / "Checker.iconset", "-o", icon], check=True)
    command = [sys.executable, "-m", "PyInstaller", "--windowed", "--icon", str(icon), "--name", NAME,
               "--osx-bundle-identifier", IDENTIFIER, "--target-arch", "universal2", "--collect-data", "certifi"]
    for filename in FILES:
        command.extend(["--add-data", f"{ROOT / filename}:."])
    subprocess.run(command + [str(ROOT / "desktop/checker.py")], check=True, cwd=stage)
    executable = app / "Contents/MacOS" / NAME
    subprocess.run(["lipo", executable, "-verify_arch", "arm64", "x86_64"], check=True)
    subprocess.run([executable, "--smoke"], check=True, timeout=40)
    (resources / "Welcome.txt").write_text(
        f"Install {NAME} {VERSION} in Applications.\n\n"
        "If the app is open, quit it before continuing. Your recordings and settings stay in place.",
        encoding="utf8")
    (resources / "ReadMeAfterInstall.txt").write_text(
        "Open dmlive Checker from Applications. On first launch, choose your recording folder, "
        "then click Check now.", encoding="utf8")
    component = stage / "Checker.pkg"
    subprocess.run(["pkgbuild", "--component", app, "--install-location", "/Applications",
                    "--identifier", IDENTIFIER, "--version", VERSION, component], check=True)
    dist = stage / "distribution.xml"
    subprocess.run(["productbuild", "--synthesize", "--package", component, dist], check=True)
    xml = dist.read_text()
    pos = xml.index(">", xml.index("<installer-gui-script")) + 1
    dist.write_text(xml[:pos] + f"""
    <title>{NAME} {VERSION}</title>
    <welcome file="Welcome.txt"/>
    <conclusion file="ReadMeAfterInstall.txt"/>
    <background file="Logo.png" alignment="bottomleft" scaling="none"/>
    <background-darkAqua file="Logo.png" alignment="bottomleft" scaling="none"/>
    """ + xml[pos:])
    subprocess.run(["productbuild", "--distribution", dist, "--resources", resources,
                    "--package-path", stage, pkg], check=True)
    subprocess.run(["pkgutil", "--payload-files", component], check=True, stdout=subprocess.DEVNULL)
    expanded = stage / "inspect"
    subprocess.run(["pkgutil", "--expand", pkg, expanded], check=True)
    if not all((expanded / "Resources" / name).is_file()
               for name in ("Logo.png", "Welcome.txt", "ReadMeAfterInstall.txt")) or not (expanded / "Checker.pkg").exists():
        raise ValueError("Missing Mac installer artwork or payload")


def debian(stage):
    deb = OUT / f"dmlive-checker_{VERSION}_all.deb"

    def write(path, content):
        dest = stage / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(content, "utf8")
        return dest

    write("DEBIAN/control", f"""Package: dmlive-checker
Version: {VERSION}
Architecture: all
Section: sound
Priority: optional
Maintainer: dmlive Checker <zzed101@users.noreply.github.com>
Depends: python3 (>= 3.10), python3-tk, python3-pil, xdg-utils, ca-certificates
Homepage: https://github.com/zzed101/dmlive-Checker
Description: Depeche Mode recording catalog and download manager
 Compare local ZIPs and folders with the DM Live wiki. Find missing
 sources, download recordings and organize them by tour and concert.
""")
    write("usr/share/applications/dmlive-checker.desktop", f"""[Desktop Entry]
Type=Application
Name={NAME}
GenericName=Recording Manager
Comment=Compare your Depeche Mode collection with the DM Live wiki
Keywords=Depeche Mode;DM Live;concerts;recordings;
TryExec=dmlive-checker
Exec=dmlive-checker
Icon=dmlive-checker
Terminal=false
Categories=AudioVideo;Audio;Music;
""")
    write("usr/bin/dmlive-checker", '#!/bin/sh\nexec /usr/bin/python3 -B /usr/share/dmlive-checker/checker.py "$@"\n').chmod(0o755)
    write("usr/share/icons/hicolor/scalable/apps/dmlive-checker.svg",
          (ROOT / "assets/dm-live-logo-check.svg").read_text("utf8"))
    write("usr/share/metainfo/com.github.zzed101.dmliveChecker.metainfo.xml", f"""<component type="desktop-application">
  <id>{IDENTIFIER}</id><name>{NAME}</name>
  <summary>Find, download and organize DM Live recordings</summary>
  <metadata_license>CC0-1.0</metadata_license>
  <launchable type="desktop-id">dmlive-checker.desktop</launchable>
  <icon type="stock">dmlive-checker</icon>
  <description><p>Compare a collection with the DM Live wiki and organize recordings by tour and concert.</p></description>
  <url type="homepage">https://github.com/zzed101/dmlive-Checker</url>
</component>""")
    data = stage / "usr/share/dmlive-checker"
    data.mkdir()
    for path in FILES + ["desktop/checker.py", "desktop/library_core.py", "desktop/features.py", "desktop/reader.py", "desktop/widgets.py", "desktop/transfers.py", "desktop/preferences.py"]:
        shutil.copyfile(ROOT / path, data / Path(path).name)
    if shutil.which("desktop-file-validate"):
        subprocess.run(["desktop-file-validate", stage / "usr/share/applications/dmlive-checker.desktop"], check=True)
    stage.chmod(0o755)
    subprocess.run(["dpkg-deb", "--root-owner-group", "--build", stage, deb], check=True)
    subprocess.run(["dpkg-deb", "--info", deb], check=True)
    subprocess.run(["xvfb-run", "-a", "/usr/bin/python3", data / "checker.py", "--smoke"], check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        {"darwin": macos, "linux": debian}[sys.platform](Path(work))

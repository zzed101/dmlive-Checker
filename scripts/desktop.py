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
FILES = ["release/VERSION", "src/ui/tours.tsv", "assets/mark.png"]


def macos(stage):
    app = stage / "dist" / (NAME + ".app")
    pkg = OUT / f"dmlive-Checker-{VERSION}-macOS-universal.pkg"
    command = [sys.executable, "-m", "PyInstaller", "--windowed", "--name", NAME,
               "--osx-bundle-identifier", IDENTIFIER, "--target-arch", "universal2", "--collect-data", "certifi"]
    for filename in FILES:
        command.extend(["--add-data", f"{ROOT / filename}:."])
    subprocess.run(command + [str(ROOT / "desktop/checker.py")], check=True, cwd=stage)
    executable = app / "Contents/MacOS" / NAME
    subprocess.run(["lipo", executable, "-verify_arch", "arm64", "x86_64"], check=True)
    subprocess.run([executable, "--smoke"], check=True, timeout=40)
    subprocess.run(["pkgbuild", "--component", app, "--install-location", "/Applications",
                    "--identifier", IDENTIFIER, "--version", VERSION, pkg], check=True)
    subprocess.run(["pkgutil", "--payload-files", pkg], check=True, stdout=subprocess.DEVNULL)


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
Depends: python3 (>= 3.10), python3-tk, xdg-utils, ca-certificates
Homepage: https://github.com/zzed101/dmlive-Checker
Description: Manage recordings from the DM Live wiki
 Compare the wiki catalogue with a local collection, queue downloads
 and group sources into tour and concert folders.
""")
    write("usr/share/applications/dmlive-checker.desktop", f"""[Desktop Entry]
Type=Application
Name={NAME}
Comment=Manage recordings from the DM Live wiki
Exec=dmlive-checker
Icon=/usr/share/dmlive-checker/mark.png
Terminal=false
Categories=AudioVideo;Audio;
""")
    write("usr/bin/dmlive-checker", '#!/bin/sh\nexec /usr/bin/python3 -B /usr/share/dmlive-checker/checker.py "$@"\n').chmod(0o755)
    data = stage / "usr/share/dmlive-checker"
    data.mkdir()
    for path in FILES + ["desktop/checker.py", "desktop/library_core.py"]:
        shutil.copyfile(ROOT / path, data / Path(path).name)
    stage.chmod(0o755)
    subprocess.run(["dpkg-deb", "--root-owner-group", "--build", stage, deb], check=True)
    subprocess.run(["dpkg-deb", "--info", deb], check=True)
    subprocess.run(["xvfb-run", "-a", "/usr/bin/python3", data / "checker.py", "--smoke"], check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        {"darwin": macos, "linux": debian}[sys.platform](Path(work))

"""Build the Windows release and verify the MSI and source archive. Requires Python 3.11+."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parents[1]
EXE = "dmliveChecker.exe"
SOURCE_FILES = (
    "Cargo.toml", "Cargo.lock", "build.rs", "README.md", "Readme.txt",
    "BUILD.md", "DOCS.md", "desktop/sample.tsv", "assets/dlc-main.png", "assets/dlc-downloads.png", "assets/dlc-reader.png", "assets/dlc-zips.png", ".github/ISSUE_TEMPLATE/problem.md", ".gitignore", "scripts/package.py", "src/ui/tours.tsv",
    "scripts/logo.swift", "scripts/window.m", "desktop/ui_check.py", ".github/workflows/desktop-ui.yml", "scripts/msi.py", "scripts/desktop.py", "desktop/checker.py", "desktop/library_core.py", "desktop/features.py", "desktop/reader.py", "desktop/widgets.py", "desktop/transfers.py", "desktop/preferences.py",
    "desktop/test_library.py", ".github/workflows/installers.yml", "release/VERSION", "release/NOTES.md",
    "assets/dm-live-logo-check.svg", "assets/app.ico", "assets/app.manifest", "assets/app.rc", "assets/mark.png",
)


def build(offline):
    env = os.environ.copy()
    # Hide the developer's directory names in compiler-generated panic locations.
    mappings = [(ROOT, "project"), (Path.home(), "profile")]
    if "CARGO_HOME" in env:
        mappings.insert(0, (Path(env["CARGO_HOME"]).resolve(), "cargo"))
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(
        f"--remap-path-prefix={path}={label}" for path, label in mappings
    )
    args = ["cargo", "build", "--release", "--locked", "--bin", "dmliveChecker",
            "--target-dir", str(ROOT / "target")]
    if offline:
        args.append("--offline")
    subprocess.run(args, cwd=ROOT, env=env, check=True)
    binary = ROOT / "target" / "release" / EXE
    data = binary.read_bytes()
    pe = int.from_bytes(data[60:64], "little")
    if data[pe:pe+6] != b"PE\0\0\x64\x86":
        raise RuntimeError("Expected a Windows x64 executable")
    for marker in [str(ROOT), str(Path.home()), "DMLIVE_TEST_PROFILE"]:
        if any(marker.encode(enc) in data for enc in ("utf-8", "utf-16le")):
            raise RuntimeError("Unexpected local path or test flag in the executable")
    return binary


def archive(dest, files):
    # Use a fixed set of release inputs. Never walk the profile or build tree.
    with ZipFile(dest, "w", compression=ZIP_DEFLATED, compresslevel=9) as z:
        for name, path in sorted(files.items()):
            z.write(path, name)
    with ZipFile(dest) as z:
        if sorted(z.namelist()) != sorted(files) or z.testzip() is not None:
            raise RuntimeError(f"Bad archive {dest.name}")
        for name, path in files.items():
            if z.read(name) != path.read_bytes():
                raise RuntimeError(f"Content mismatch for {name}")
    print(hashlib.sha256(dest.read_bytes()).hexdigest(), dest.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "dist")
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["package"]["version"]
    rc = (ROOT / "assets/app.rc").read_text("utf-8")
    fields = [f'{key} {version.replace(".", ",")},0' for key in ("FILEVERSION", "PRODUCTVERSION")]
    fields.extend(f'"{key}", "{version}.0"' for key in ("FileVersion", "ProductVersion"))
    guide = ROOT / "Readme.txt"
    if not all(item in rc for item in fields) or not guide.read_text("utf-8").startswith(f"dmlive Checker {version} "):
        parser.error("Update the Windows resource and user guide to match Cargo.toml")
    binary = build(args.offline)
    sources = {name: ROOT / name for name in SOURCE_FILES}
    for directory in ("src", "tests"):
        for path in (ROOT / directory).rglob("*.rs"):
            sources[path.relative_to(ROOT).as_posix()] = path
    for name in ("LICENSE", "LICENSE.md", "NOTICE", "THIRD-PARTY-NOTICES.txt"):
        if (ROOT / name).is_file():
            sources[name] = ROOT / name
    args.out.mkdir(parents=True, exist_ok=True)
    archive(args.out / f"dmlive-Checker-{version}-Source.zip", sources)
    from msi import build as build_msi
    build_msi(binary, "x64", args.out)



if __name__ == "__main__":
    main()

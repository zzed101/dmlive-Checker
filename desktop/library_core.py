"""Catalogue, file and update operations for the macOS and Linux edition."""
from pathlib import Path, PurePosixPath
import features
import ctypes
import os
import re
import shutil
import stat
import sys
import uuid
from contextlib import contextmanager
from urllib.parse import urlsplit, unquote, urlencode
from urllib.request import build_opener, HTTPRedirectHandler, Request
import xml.etree.ElementTree as ET
import zipfile
import zlib

if getattr(sys, "frozen", False):
    import certifi
    os.environ["SSL_CERT_FILE"] = certifi.where()

BASE = Path(__file__).resolve().parent
DATA = BASE if (BASE / "VERSION").exists() else BASE.parent / "release"
VERSION = (DATA / "VERSION").read_text().strip()
REPO = "https://github.com/zzed101/dmlive-Checker"
WIKI = "https://dmlive.wiki"
API = (WIKI + "/w/api.php?action=query&list=exturlusage&euquery=media.dmlive.wiki/downloads/"
       "&euprotocol=https&eunamespace=0&euprop=title%7Curl%7Cids&eulimit=500&format=xml")
TOURS = {}
for line in (DATA / "tours.tsv" if DATA == BASE else BASE.parent / "src/ui/tours.tsv").read_text("utf8").splitlines():
    artist, tour, days = line.split("\t")
    for day in days.split():
        TOURS[artist, day] = tour


class SameHost(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        dest = urlsplit(newurl)
        if dest.scheme != "https" or dest.netloc != urlsplit(req.full_url).netloc:
            raise ValueError("Unexpected download host")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def request(url, **headers):
    return build_opener(SameHost).open(Request(url, headers={"User-Agent": "dmlive-Checker/" + VERSION, **headers}), timeout=60 if urlsplit(url).netloc == "media.dmlive.wiki" else 30)


def latest():
    with request(REPO + "/releases/latest") as reply:
        match = re.fullmatch(re.escape(REPO) + r"/releases/tag/v(\d+\.\d+\.\d+)", reply.url)
        if not match:
            raise ValueError("No stable GitHub release found")
        v = match[1]
        return v if tuple(map(int, v.split("."))) > tuple(map(int, VERSION.split("."))) else None


def filename(url):
    parsed = urlsplit(url)
    if parsed.scheme != "https" or parsed.netloc != "media.dmlive.wiki" or not parsed.path.startswith("/downloads/"):
        raise ValueError("Unexpected source")
    name = unquote(parsed.path.rsplit("/", 1)[-1], errors="strict")
    if not name.lower().endswith(".zip") or name.startswith(".") or re.search(r"[/\\:\x00-\x1f]", name):
        raise ValueError("Invalid archive name")
    return name


def catalogue():
    result, seen, url = {}, set(), API
    while url not in seen and len(seen) < 100:
        seen.add(url)
        with request(url) as reply:
            doc = ET.fromstring(reply.read(8 * 1024 * 1024))
        if doc.find("query/exturlusage") is None:
            raise ValueError("Invalid wiki response")
        for item in doc.findall("query/exturlusage/eu"):
            media = item.get("url", "")
            try:
                name = filename(media)
            except ValueError:
                continue
            result.setdefault(name, [item.get("title", name), media, item.get("pageid", "")])
        nxt = doc.find("continue")
        if nxt is None and result:
            return result
        if nxt is None or not nxt.get("eucontinue"):
            break
        url = API + "&" + urlencode({k: nxt.get(k, "") for k in ("eucontinue", "continue")})
    raise ValueError("Incomplete wiki index. Keeping the last successful check.")


def scan(root, records, legacy=None):
    if not root.is_dir():
        raise ValueError("Choose an available recording folder")
    found = {}
    stems = {n[:-4]: n for n in records}
    def failed(err):
        raise err
    for folder, dirs, files in os.walk(root, onerror=failed):
        parent = Path(folder)
        for d in dirs.copy():
            path = parent / d
            if d.startswith(".") or path.is_symlink():
                dirs.remove(d)
            elif legacy is not None and d not in stems and show_key(d):
                legacy.append(path)
                dirs.remove(d)
            elif d in stems:
                dirs.remove(d)
                found.setdefault(stems[d], []).append(path)
        for f in files:
            path = parent / f
            if legacy is not None and f not in records and f.lower().endswith(".zip") and show_key(f[:-4]) and not path.is_symlink() and path.is_file():
                legacy.append(path)
            if f in records and not path.is_symlink() and path.is_file() and path.stat().st_size:
                found.setdefault(f, []).append(path)
    return found


def event(name, title):
    show = re.split(r"/(?:[^/]* )?Source \d+", title, maxsplit=1, flags=re.I)
    concert = ""
    if len(show) == 2 and re.match(r"\d{4}-\d\d-(?:\d\d|xx) ", show[0]):
        concert = re.sub(r"[/\\:\x00-\x1f]", "-", show[0]).strip()
    match = re.match(r"(dm|dg-ss|dg|mlg)(\d{4}-\d\d-\d\d)", name.lower())
    return TOURS.get(match.groups(), "") if match else "", concert


def destination(root, name, title, opts):
    tour, concert = event(name, title)
    if opts.get("concert"):
        concert = features.folder(opts.get("pattern"), concert)
    path = root
    for part in [opts.get("routes", {}).get(tour) if opts.get("tour") else None,
                 concert if opts.get("concert") else None]:
        if not part:
            continue
        if Path(part).is_absolute() or ".." in Path(part).parts:
            raise ValueError("Invalid folder assignment")
        for step in Path(part).parts:
            path /= step
            if path.is_symlink() or (path.exists() and not path.is_dir()):
                raise ValueError("Unsafe destination " + str(path))
        if part != concert and not path.is_dir():
            raise ValueError("Missing tour folder " + str(path))
    return path


def move(src, dest):
    """Atomic no-replace rename on both supported platforms."""
    if os.name == "nt":
        return os.rename(src, dest)
    lib = ctypes.CDLL(None, use_errno=True)
    a, b = os.fsencode(src), os.fsencode(dest)
    if sys.platform == "darwin":
        rc = lib.renamex_np(a, b, 4)  # RENAME_EXCL
    elif sys.platform == "linux":
        rc = lib.renameat2(-100, a, -100, b, 1)  # RENAME_NOREPLACE
    else:
        return os.rename(src, dest)
    if rc:
        raise OSError(ctypes.get_errno(), os.strerror(ctypes.get_errno()), str(dest))


def show_key(stem):
    match = re.match(r"([a-z]{2,10}\d{4}-\d\d-\d\d)\.[^.]+\..+", stem.lower())
    return match[1] if match else None


def preview(root, records, opts):
    moves, skipped, legacy = [], [], []
    found = scan(root, records, legacy)
    shows = {}
    for name, row in records.items():
        key = show_key(name[:-4])
        tour, concert = event(name, row[0])
        if key and concert and concert.startswith(key[-10:]):
            shows.setdefault(key, {}).setdefault((tour, concert), name)
    for path in legacy:
        choices = shows.get(show_key(path.name), {})
        if len(choices) != 1:
            skipped.append(f"{path.name} — no unique artist and concert date")
            continue
        name = next(iter(choices.values()))
        found.setdefault(name, []).append(path)
    for name, paths in found.items():
        try:
            target = destination(root, name, records[name][0], opts)
        except ValueError as exc:
            skipped.append(f"{name} — {exc}")
            continue
        if target == root:
            continue
        if len({p.name for p in paths}) < len(paths):
            skipped.append(name)
            continue
        for p in paths:
            if opts.get("tour") and p.parent != root and event(name, records[name][0])[0] not in opts.get("routes", {}) and p.parent != target:
                skipped.append(f"{p.name} — assign the tour folder first")
                continue
            if p.parent == target:
                continue
            dest = target / p.name
            if dest.exists() or dest.is_symlink() or p in dest.parents:
                skipped.append(name)
                continue
            moves.append((name, p, dest, p.lstat()))
    moves.sort(key=lambda item: str(item[2]).casefold())
    return moves, skipped


def relocate(root, records, opts, moves):
    errors = []
    for name, src, dest, stamp in moves:
        try:
            now = src.lstat()
            if (now.st_mtime_ns != stamp.st_mtime_ns or now.st_size != stamp.st_size
                    or src.resolve() != src or not src.is_relative_to(root) or not os.path.samestat(src.lstat(), stamp)
                    or destination(root, name, records[name][0], opts) != dest.parent):
                raise ValueError("Path changed during review")
            dest.parent.mkdir(exist_ok=True)
            move(src, dest)
        except (OSError, ValueError) as e:
            errors.append(f"{src} — {e}")
    return errors


def verify(folder, manifest, tick=None):
    if not manifest:
        raise ValueError("Empty archive")
    for relative, size, crc in manifest:
        path = folder / relative
        if path.resolve() != path or not path.is_file():
            raise ValueError("Invalid extracted file")
        count = checksum = 0
        with path.open("rb") as f:
            while chunk := f.read(1024 * 1024):
                checksum = zlib.crc32(chunk, checksum)
                count += len(chunk)
                if tick:
                    tick("Verifying", path.name, count, size, len(chunk))
        if (count, checksum) != (size, crc):
            raise ValueError(f"Verification failed for {path.name}. ZIP retained.")


@contextmanager
def staging(dir):
    path = Path(dir) / (".dmlive-" + uuid.uuid4().hex)
    path.mkdir(mode=0o755 if os.name == "nt" else 0o700)
    try:
        yield path
    finally:
        if path.exists():
            shutil.rmtree(path)


def find_zips(root, busy):
    items, skipped = [], []
    names = {name.casefold() for name in busy}
    def failed(exc):
        skipped.append(str(exc))
    for folder, dirs, files in os.walk(root, onerror=failed, followlinks=False):
        parent = Path(folder)
        dirs[:] = [d for d in dirs if not d.startswith(".dmlive-") and not (parent/d).is_symlink()]
        for name in files:
            path = parent/name
            if path.suffix.casefold() != ".zip" or path.is_symlink():
                continue
            try:
                target = path.with_suffix("")
                if target.exists() or target.is_symlink() or not path.is_file():
                    continue
                meta = path.lstat()
                if name.casefold() in names:
                    skipped.append(f"{path.relative_to(root)} — Already in the download queue")
                elif not meta.st_size:
                    skipped.append(f"{path.relative_to(root)} — Empty ZIP")
                else:
                    items.append((path, meta))
            except OSError as exc:
                failed(exc)
    return sorted(items), skipped


def extract_checked(root, path, original, delete, progress=None):
    if path.resolve() != path or not path.is_relative_to(root):
        raise ValueError("The ZIP path changed after review.")
    now = path.lstat()
    if not os.path.samestat(original, now) or (original.st_size,original.st_mtime_ns) != (now.st_size,now.st_mtime_ns):
        raise ValueError("The ZIP changed after review.")
    extract(path, delete, progress)


def extract(path, delete, progress=None):
    folder = path.with_suffix("")
    original = path.lstat()
    if not stat.S_ISREG(original.st_mode):
        raise ValueError("Invalid archive")
    with zipfile.ZipFile(path) as z, staging(dir=path.parent) as temp:
        items = z.infolist()
        if len(items) > 100000 or sum(i.file_size for i in items) > max(512 << 20, original.st_size * 100):
            raise ValueError("Unexpected archive expansion")
        strip = all(i.filename.startswith(folder.name + "/") for i in items)
        total = sum(i.file_size for i in items) * (2 if delete else 1)
        processed = 0

        def tick(stage, name, count, size, delta):
            nonlocal processed
            processed += delta
            if progress:
                progress(stage, name, count * 100 // size if size else 100,
                         processed * 100 // total if total else 100)

        manifest = []
        for i in items:
            p = PurePosixPath(i.filename)
            if (p.is_absolute() or ".." in p.parts or "\\" in i.filename or stat.S_ISLNK(i.external_attr >> 16)
                    or p.suffix.lower() in {".app", ".command", ".desktop", ".sh", ".exe", ".pkg", ".msi"}):
                raise ValueError("Unsafe archive entry")
            relative = Path(*p.parts[int(strip):])
            out = Path(temp) / relative
            if i.is_dir():
                if i.file_size:
                    raise ValueError("Invalid directory")
                out.mkdir(parents=True, exist_ok=True)
                continue
            out.parent.mkdir(parents=True, exist_ok=True)
            with z.open(i) as src, out.open("xb") as dst:
                written = 0
                while chunk := src.read(1024 * 1024):
                    dst.write(chunk)
                    written += len(chunk)
                    tick("Extracting", out.name, written, i.file_size, len(chunk))
            if out.stat().st_size != i.file_size:
                raise ValueError("Incomplete extraction")
            manifest.append((relative, i.file_size, i.CRC))
        if not manifest:
            raise ValueError("Empty archive")
        move(Path(temp), folder)
    if delete:
        verify(folder, manifest, tick)
        now = path.lstat()
        if not os.path.samestat(original, now) or now.st_mtime_ns != original.st_mtime_ns or now.st_size != original.st_size:
            raise ValueError("ZIP changed. Kept the archive.")
        path.unlink()


def download(root, name, row, opts, progress=None, policy=None):
    title, url, _ = row
    if filename(url) != name:
        raise ValueError("Archive name changed")
    target = destination(root, name, title, opts)
    target.mkdir(exist_ok=True)
    with staging(dir=target) as tmp:
        path = Path(tmp) / "download"
        transfer(url, path, opts.get("connections", 1), progress)
        with zipfile.ZipFile(path) as z:
            if not z.infolist():
                raise ValueError("Empty archive")
        move(path, target / name)
    enabled, delete = policy() if policy else (opts.get("extract"), opts.get("delete"))
    if enabled:
        extract(target / name, delete)


def transfer(url, path, connections, progress):
    from http.client import IncompleteRead, RemoteDisconnected
    from urllib.error import HTTPError, URLError
    from email.utils import parsedate_to_datetime
    import ssl
    import time

    def retry(fn):
        for attempt in range(5):
            try:
                return fn()
            except (TimeoutError, ConnectionError, IncompleteRead, RemoteDisconnected, URLError, ssl.SSLEOFError) as exc:
                delay = 2 << attempt
                if attempt == 4:
                    raise
                if isinstance(exc, HTTPError):
                    if exc.code not in (408, 429, 500, 502, 503, 504):
                        raise
                    hint = exc.headers.get("Retry-After")
                    if hint:
                        delay = max(delay, int(hint) if hint.isdecimal() else
                                    parsedate_to_datetime(hint).timestamp()-time.time())
                    elif exc.code == 429:
                        delay = 30
                    exc.close()
                elif isinstance(exc, URLError) and isinstance(exc.reason, ssl.SSLCertVerificationError):
                    raise
                if delay > 3600:
                    raise
                until = time.monotonic() + delay
                while (remaining := until-time.monotonic()) > 0:
                    if progress:
                        with lock:
                            progress(received, total)
                    time.sleep(min(.25,remaining))

    total = 0
    # Split only with a strong entity tag and validated ranges.
    from concurrent.futures import ThreadPoolExecutor
    from threading import Lock
    from urllib.error import HTTPError

    lanes = max(1, min(5, int(connections)))
    received = 0
    lock = Lock()
    def report(count, total):
        nonlocal received
        with lock:
            received += count
            if progress:
                progress(received, total)

    def single():
        nonlocal received,total
        received = total = 0
        with request(url) as src, path.open("r+b") as dst:
            dst.truncate()
            total = int(src.headers.get("Content-Length", 0))
            if src.status != 200:
                raise ValueError("Expected a complete download")
            while chunk := src.read(256 * 1024):
                dst.write(chunk)
                report(len(chunk), total)
            if total and dst.tell() != total:
                raise ConnectionError("Incomplete download")

    path.touch(exist_ok=False)
    if lanes == 1:
        return retry(single)
    try:
        with retry(lambda: request(url, Range="bytes=0-0")) as probe:
            match = re.fullmatch(r"bytes 0-0/(\d+)", probe.headers.get("Content-Range", ""))
            tag = probe.headers.get("ETag", "")
            safe = probe.status == 206 and match and re.fullmatch('"[^"]+"', tag) and len(probe.read(2)) == 1
    except HTTPError as exc:
        if exc.code not in (400, 416):
            raise
        safe = False
    if not safe or int(match[1]) < 4 * 1024 * 1024:
        return retry(single)
    total = int(match[1])

    def part(i):
        start, end = total*i//lanes, total*(i+1)//lanes-1
        def fetch_remaining():
            nonlocal start
            if start <= end:
                fetch()
        def fetch():
            nonlocal start
            bounds = f"{start}-{end}"
            with request(url, **{"Range":"bytes="+bounds, "If-Range":tag}) as src, path.open("r+b") as dst:
                if (src.status != 206 or src.headers.get("ETag") != tag or
                        src.headers.get("Content-Range") != f"bytes {bounds}/{total}"):
                    raise ValueError("The server changed the recording during download.")
                dst.seek(start)
                while chunk := src.read(256 * 1024):
                    if dst.tell()+len(chunk) > end+1:
                        raise ValueError("Invalid range")
                    dst.write(chunk)
                    start += len(chunk)
                    report(len(chunk), total)
                if dst.tell() != end+1:
                    raise ConnectionError("Incomplete range")
        retry(fetch_remaining)
    with ThreadPoolExecutor(max_workers=lanes) as workers:
        list(workers.map(part, range(lanes)))


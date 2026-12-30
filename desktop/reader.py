"""Read the wiki's parsed HTML as text. Never execute embedded page content."""
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import sqlite3
import threading
from urllib.error import HTTPError
import subprocess
import sys
import tempfile
import tkinter as tk
from tkinter import ttk, filedialog
from zipfile import ZipFile
from widgets import button, Combo, label, place, popup, rule
from urllib.parse import quote, urlencode, urljoin, urlsplit
import webbrowser
import library_core as core


def title(row, concert):
    return re.split(r"/(?:[^/]* )?Source \d+", row[0], maxsplit=1, flags=re.I)[0] if concert else row[0]


def url(row, concert):
    if not concert and str(row[2]).isdigit():
        return core.WIKI + "/w/index.php?curid=" + str(row[2])
    return core.WIKI + "/wiki/" + quote(title(row, concert).replace(" ", "_"))


class Article(HTMLParser):
    def __init__(self):
        super().__init__()
        self.lines, self.images, self.text = [], [], []
        self.skip = []
        self.ignore = False

    def flush(self, heading=False):
        line = " ".join("".join(self.text).split())
        self.text = []
        if heading:
            self.ignore = line.lower().startswith(("download", "watch", "listen", "stream", "external links"))
        if line and not self.ignore and not re.search(r"listen to .*below|download .*zip|watch .*below", line, re.I):
            self.lines.append(("## " if heading else "") + line)

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag in {"script", "style", "iframe", "video", "audio", "sup", "nav"} or (
                tag in {"div", "span", "table"} and re.search(r"mw-editsection|navbox|toclimit|noprint", a.get("class") or "")):
            self.skip.append(tag)
        elif self.skip:
            if tag == self.skip[-1]:
                self.skip.append(tag)
        elif tag in {"p", "br", "li", "tr", "h2", "h3", "h4"}:
            self.flush()
        elif tag == "img" and not self.ignore and a.get("src"):
            src = urljoin(core.WIKI, a["src"])
            parts = urlsplit(src)
            if (parts.scheme == "https" and parts.netloc == "dmlive.wiki"
                    and parts.path.lower().endswith((".png", ".jpg", ".jpeg", ".gif"))
                    and src not in self.images and len(self.images) < 60):
                self.images.append(src)

    def handle_endtag(self, tag):
        if self.skip:
            if tag == self.skip[-1]:
                self.skip.pop()
        elif tag in {"h2", "h3", "h4", "p", "li", "tr", "div"}:
            self.flush(tag.startswith("h"))
        elif tag in {"td", "th"}:
            self.text.append("  ")

    def handle_data(self, data):
        if not self.skip:
            self.text.append(data)


def fetch(store, row, concert, refresh=False, *, revision=None, stop=None):
    # Background jobs only need completeness, never materialize an entire gallery.
    def request(address):
        if stop is not None and stop.wait(0.35):
            raise InterruptedError()
        return core.request(address)

    key = url(row, concert)
    store.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(store / "reader.sqlite")
    try:
        db.execute("CREATE TABLE IF NOT EXISTS pages (url TEXT PRIMARY KEY, rev INTEGER, body TEXT, images TEXT)")
        db.execute("CREATE TABLE IF NOT EXISTS images (url TEXT PRIMARY KEY, data BLOB)")
        cached = db.execute("SELECT rev,body,images FROM pages WHERE url=?", (key,)).fetchone()
        downloaded = not cached or refresh or (revision is not None and revision != cached[0])
        if downloaded:
            params = {"action": "parse", "prop": "text|revid", "format": "json", "formatversion": 2, "redirects": 1}
            if not concert and str(row[2]).isdigit():
                params["pageid"] = row[2]
            else:
                params["page"] = title(row, concert)
            with request(core.WIKI + "/w/api.php?" + urlencode(params)) as reply:
                data = json.loads(reply.read(8 << 20))
            if "parse" not in data:
                raise ValueError("The wiki has no article for this release.")
            page = data["parse"]
            if not cached or cached[0] != page["revid"]:
                article = Article()
                article.feed(page["text"])
                article.flush()
                cached = (page["revid"], "\n\n".join(article.lines), json.dumps(article.images))
                db.execute("INSERT INTO pages VALUES(?,?,?,?) ON CONFLICT(url) DO UPDATE SET "
                           "rev=excluded.rev,body=excluded.body,images=excluded.images WHERE excluded.rev>=pages.rev",
                           (key, *cached))
                db.commit()
        if stop is not None or downloaded:
            complete = True
            for src in json.loads(cached[2]):
                if db.execute("SELECT 1 FROM images WHERE url=?", (src,)).fetchone():
                    continue
                try:
                    with request(src) as reply:
                        blob = reply.read((5 << 20) + 1)
                    if blob and len(blob) <= 5 << 20:
                        db.execute("INSERT OR IGNORE INTO images VALUES(?,?)", (src, blob))
                        db.commit()
                    else:
                        complete = False
                except HTTPError as exc:
                    if stop is not None and exc.code in (429, 503):
                        raise
                    complete = False
                except (OSError, ValueError):
                    if stop is not None and stop.is_set():
                        raise InterruptedError()
                    complete = False
            if stop is not None:
                return complete
        images = []
        for src in json.loads(cached[2]):
            result = db.execute("SELECT data FROM images WHERE url=?", (src,)).fetchone()
            if result:
                images.append((src, result[0]))
        return row, concert, cached[1], images
    finally:
        db.close()


class Offline:
    """One paced sync. The UI reads immutable progress snapshots on its own thread."""
    def __init__(self):
        self.stop = threading.Event()
        self.thread = None
        self.progress = ""
        self.issues = ()

    def start(self, store, records):
        if self.thread and self.thread.is_alive():
            return
        self.thread = threading.Thread(target=self.sync, args=(store, list(records.values())), daemon=True)
        self.thread.start()

    def sync(self, store, rows):
        pages = {}
        for row in rows:
            if not str(row[2]).isdigit():
                continue
            pages.setdefault(title(row, False), (row, False))
            pages.setdefault(title(row, True), (row, True))
        total = len(pages)
        ready = 0
        issues = []
        self.progress = f"Checking {total} pages"
        self.issues = ()
        try:
            names = list(pages)
            for i in range(0, total, 15):
                if self.stop.wait(.35):
                    return
                batch = names[i:i+15]
                params = dict(action="query", prop="info", titles="|".join(batch),
                              format="json", formatversion=2)
                with core.request(core.WIKI + "/w/api.php?" + urlencode(params)) as reply:
                    query = json.loads(reply.read(2 << 20))["query"]
                normalized = {x["from"]:x["to"] for x in query.get("normalized", [])}
                revisions = {p["title"]:p.get("lastrevid") for p in query["pages"]}
                for name in batch:
                    if self.stop.is_set():
                        return
                    rev = revisions.get(normalized.get(name, name))
                    row, concert = pages[name]
                    try:
                        if not rev:
                            issues.append(f"{name} — Page unavailable")
                        elif fetch(store, row, concert, revision=rev, stop=self.stop):
                            ready += 1
                        else:
                            issues.append(f"{name} — Missing images")
                    except HTTPError as exc:
                        if exc.code in (429, 503):
                            raise
                        issues.append(f"{name} — {exc}")
                    except (OSError, ValueError, KeyError) as exc:
                        issues.append(f"{name} — {exc}")
                    self.progress = f"{ready} of {total} pages ready    ·    {len(issues)} issues"
                    self.issues = tuple(issues[:100])
        except Exception as exc:
            self.progress = f"Sync interrupted after {ready} of {total} pages"
            self.issues = (str(exc), *issues[:99])


def photo(blob):
    if blob.startswith(b"\xff\xd8"):
        if sys.platform == "darwin":
            with tempfile.TemporaryDirectory() as folder:
                src = Path(folder) / "photo.jpg"
                src.write_bytes(blob)
                dst = src.with_suffix(".png")
                subprocess.run(["sips", "-s", "format", "png", "-Z", "1024", str(src), "--out", str(dst)],
                               check=True, stdout=subprocess.DEVNULL, timeout=12)
                blob = dst.read_bytes()
        else:
            from PIL import Image
            from io import BytesIO
            with Image.open(BytesIO(blob)) as im:
                im.thumbnail((980, 740))
                png = BytesIO()
                im.save(png, "PNG")
                blob = png.getvalue()
    return tk.PhotoImage(data=blob)


class Gallery(tk.Canvas):
    def __init__(self, owner, toggle):
        super().__init__(owner, highlightthickness=0, borderwidth=0, cursor="hand2", takefocus=True)
        self.skin = self._root().skin
        self.configure(background=self.skin.paper)
        self.toggle = toggle
        self.picture = None
        self.dragged = True
        self.bind("<Configure>", self.fit)
        self.bind("<ButtonPress-1>", self.press)
        self.bind("<B1-Motion>", self.drag)
        self.bind("<ButtonRelease-1>", self.release)
        self.bind("<Return>", lambda _: toggle())
        for event in ("<MouseWheel>", "<Button-4>", "<Button-5>"):
            self.bind(event, self.wheel)

    def display(self, blob):
        try:
            self.picture = photo(blob)
        except (OSError, ImportError, tk.TclError, subprocess.SubprocessError, ValueError):
            self.picture = None
        self.fit()

    def fit(self, *_):
        self.x, self.y = self.winfo_width()//2, self.winfo_height()//2
        if self.picture:
            self.scale = min(1, max(1, self.x*2-12)/self.picture.width(),
                             max(1, self.y*2-12)/self.picture.height())
        self.draw()

    def draw(self):
        self.delete("all")
        if not self.picture:
            self.view = None
            self.create_text(self.x, self.y, text="Preview unavailable", fill=self.skin.muted)
            return
        from fractions import Fraction
        ratio = Fraction(max(1/128, self.scale)).limit_denominator(max(8, round(1/self.scale)))
        self.view = tk.PhotoImage()
        self.tk.call(self.view, "copy", self.picture, "-subsample", ratio.denominator,
                     "-zoom", ratio.numerator)
        self.create_image(self.x, self.y, image=self.view, tags="photo")

    def wheel(self, e):
        if self.picture:
            target = self.scale * (1.25 if e.delta > 0 or e.num == 4 else .8)
            scale = min(4, 3072/max(self.picture.width(),self.picture.height()), max(.05, target))
            self.x = e.x + (self.x-e.x)*scale/self.scale
            self.y = e.y + (self.y-e.y)*scale/self.scale
            self.scale = scale
            self.draw()
        return "break"

    def press(self, e):
        self.start = (e.x, e.y, self.x, self.y)
        self.dragged = False

    def drag(self, e):
        x, y, cx, cy = self.start
        if abs(e.x-x)+abs(e.y-y) > 3:
            self.dragged = True
        if self.dragged and self.picture:
            dx, dy = self.view.width()/2, self.view.height()/2
            self.x = max(12-dx, min(self.winfo_width()+dx-12, cx+e.x-x))
            self.y = max(12-dy, min(self.winfo_height()+dy-12, cy+e.y-y))
            self.coords("photo", self.x, self.y)

    def release(self, e):
        if not self.dragged:
            self.toggle()
        self.dragged = True


def image_files(images):
    for n, (src, blob) in enumerate(images, 1):
        yield f"{n:02d} - {Path(urlsplit(src).path).name}", blob


def export_images(folder, images):
    # Avoid overwriting a previous export, including on case-insensitive volumes.
    targets = [(folder / name, blob) for name, blob in image_files(images)]
    for path, _ in targets:
        if path.exists() or path.is_symlink():
            raise FileExistsError(f"{path.name} already exists. Choose another folder.")
    for path, blob in targets:
        with path.open("xb") as file:
            file.write(blob)


def show(app, article):
    win = app.dialog("Reader", width=1000, height=650, resize=True)
    win.minsize(720, 425)
    panels = {}
    zoomed = False
    active = article[1]
    row = article[0]
    skin = app.skin
    status, selection = tk.StringVar(), tk.StringVar()
    tabs = [button(win, caption, lambda i=i: load(i), 12+124*i, 0, 124, "tab", 44)
            for i, caption in enumerate(("Recording", "Concert"))]
    rule(win, 44, 0)
    button(win, "Open in browser", lambda: webbrowser.open(url(row, active)), -158, 8, 144)
    label(win, status, 12, -38, -502, "muted", 26)
    text = tk.Text(win, wrap="word", padx=20, pady=14, background=skin.paper, foreground=skin.ink,
                   selectbackground=skin.select, selectforeground=skin.ink, highlightthickness=0,
                   font=(skin.regular.actual("family"), -14), relief="flat", spacing2=4)
    bar = ttk.Scrollbar(win, command=text.yview)
    text.configure(yscrollcommand=bar.set)
    text.tag_configure("title", font=(skin.regular.actual("family"), -21, "bold"), spacing3=14)
    text.tag_configure("heading", font=(skin.regular.actual("family"), -16, "bold"),
                       foreground=skin.blue, spacing1=10, spacing3=8)
    sections = {}
    combo = Combo(win, selection, [], lambda: text.yview(sections[selection.get()]), 272, 10, 186)

    def toggle():
        nonlocal zoomed
        zoomed = not zoomed
        layout()
    gallery = Gallery(win, toggle)
    prev = button(win, "Previous", lambda: change(-1), 0, 0, 100)
    nxt = button(win, "Next", lambda: change(1), 0, 0, 100)

    def layout(event=None):
        if (event and event.widget != win) or active not in panels:
            return
        width, height = win.winfo_width(), win.winfo_height()
        count = len(panels[active]["images"])
        rail = width-24 if zoomed else min(450, max(210, int(width*.34)))
        left = width-rail-12
        if count:
            place(gallery, left, 50, rail, height-100-(36 if count>1 else 0))
        else:
            gallery.place_forget()
        if count > 1:
            half = (rail-8)//2
            place(prev, left, -78, half)
            place(nxt, left+half+8, -78, rail-half-8)
        else:
            prev.place_forget()
            nxt.place_forget()
        if not zoomed:
            end = left-12 if count else width-12
            place(text, 12, 50, end-26, height-100)
            place(bar, end-14, 50, 14, height-100)
        else:
            text.place_forget()
            bar.place_forget()
        if not zoomed and len(sections)>1:
            place(combo, 272, 10, 186, 25)
        else:
            combo.place_forget()

    def change(delta):
        panel = panels[active]
        images = panel["images"]
        if images:
            panel["index"] = index = (panel["index"]+delta) % len(images)
            gallery.display(images[index][1])
            status.set(f"Saved copy    ·    Image {index+1} of {len(images)}    ·    Click to resize, scroll to zoom")
        else:
            status.set("Saved copy")

    def render(which):
        nonlocal active, zoomed
        active, zoomed = which, False
        for i, tab in enumerate(tabs):
            tab.change(active=i == which)
        panel = panels[which]
        sections.clear()
        sections["On this page"] = "1.0"
        text.configure(state="normal")
        text.delete("1.0", "end")
        text.insert("end", title(row, which) + "\n", "title")
        for line in panel["body"].split("\n\n"):
            if line.startswith("## "):
                sections.setdefault(line[3:], text.index("end-1c"))
                text.insert("end", line[3:] + "\n", "heading")
            else:
                text.insert("end", line + "\n\n")
        text.configure(state="disabled")
        combo.values = list(sections)
        selection.set(combo.values[0])
        layout()
        text.yview_moveto(panel["offset"])
        change(0)

    def accept(doc):
        if win.winfo_exists():
            _, which, body, images = doc
            old = panels.get(which, {})
            panels[which] = dict(body=body, images=images, index=old.get("index",0), offset=old.get("offset",0))
            render(which)

    def load(which, force=False):
        if app.reading:
            return
        panels[active]["offset"] = text.yview()[0]
        if which in panels and not force:
            render(which)
        else:
            status.set("Opening article…")
            def work():
                try:
                    return fetch(app.store, row, which, force)
                except Exception as exc:
                    return exc
            def ready(result):
                if not win.winfo_exists():
                    return
                if isinstance(result, Exception):
                    status.set("Could not load this page. Showing the saved copy.")
                    app.info(str(result))
                else:
                    accept(result)
            app.open_article(work, ready)

    def markdown():
        return f"# {title(row, active)}\n\n{panels[active]['body']}\n\n{url(row, active)}\n"

    def save(kind):
        images, index = panels[active]["images"], panels[active]["index"]
        name = title(row, active).replace("/", " - ")
        if kind == "image":
            name = Path(urlsplit(images[index][0]).path).name
        else:
            name += ".md" if kind == "text" else ".zip"
        if kind == "folder":
            dest = filedialog.askdirectory(parent=win, title="Save all images in this folder")
        else:
            dest = filedialog.asksaveasfilename(parent=win, initialfile=name, defaultextension=Path(name).suffix)
        if not dest:
            return
        try:
            if kind == "text":
                Path(dest).write_text(markdown(), "utf8")
            elif kind == "image":
                Path(dest).write_bytes(images[index][1])
            elif kind == "folder":
                export_images(Path(dest), images)
            else:
                with ZipFile(dest, "w") as archive:
                    for filename, blob in image_files(images):
                        archive.writestr(filename, blob)
            status.set("Saved " + Path(dest).name)
        except OSError as exc:
            app.info(str(exc))

    def menu():
        has_images = panels[active]["images"]
        items = [("Save image…", (lambda: save("image")) if has_images else None),
                 ("Save all images as ZIP…", (lambda: save("all")) if has_images else None),
                 ("Save all images to folder…", (lambda: save("folder")) if has_images else None),
                 ("", None), ("Save Markdown…", lambda: save("text"))]
        popup(win, items, save_btn.winfo_rootx(), save_btn.winfo_rooty()-116)

    def copy():
        app.copy(markdown())
        status.set("Markdown copied")

    button(win, "Copy Markdown", copy, -486, -39, 112)
    save_btn = button(win, "Save  ▼", menu, -366, -39, 112)
    button(win, "Refresh", lambda: load(active, True), -246, -39, 112)
    button(win, "Close", win.destroy, -126, -39, 112)
    win.bind("<Configure>", layout)
    win.bind("<Escape>", lambda _: toggle() if zoomed else win.destroy())
    accept(article)

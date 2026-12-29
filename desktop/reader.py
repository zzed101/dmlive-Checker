"""Read the wiki's parsed HTML as text. Never execute embedded page content."""
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import sqlite3
import subprocess
import sys
import tempfile
import tkinter as tk
from tkinter import ttk, filedialog, messagebox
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


def fetch(store, row, concert, refresh=False):
    key = url(row, concert)
    store.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(store / "reader.sqlite")
    try:
        db.execute("CREATE TABLE IF NOT EXISTS pages (url TEXT PRIMARY KEY, rev INTEGER, body TEXT, images TEXT)")
        db.execute("CREATE TABLE IF NOT EXISTS images (url TEXT PRIMARY KEY, data BLOB)")
        cached = db.execute("SELECT rev,body,images FROM pages WHERE url=?", (key,)).fetchone()
        if not cached or refresh:
            params = {"action": "parse", "prop": "text|revid", "format": "json", "formatversion": 2, "redirects": 1}
            if not concert and str(row[2]).isdigit():
                params["pageid"] = row[2]
            else:
                params["page"] = title(row, concert)
            with core.request(core.WIKI + "/w/api.php?" + urlencode(params)) as reply:
                data = json.loads(reply.read(8 << 20))
            if "parse" not in data:
                raise ValueError("The wiki has no article for this release.")
            page = data["parse"]
            if not cached or cached[0] != page["revid"]:
                article = Article()
                article.feed(page["text"])
                article.flush()
                cached = (page["revid"], "\n\n".join(article.lines), json.dumps(article.images))
                db.execute("INSERT OR REPLACE INTO pages VALUES(?,?,?,?)", (key, *cached))
                db.commit()
            for src in json.loads(cached[2]):
                if db.execute("SELECT 1 FROM images WHERE url=?", (src,)).fetchone():
                    continue
                try:
                    with core.request(src) as reply:
                        blob = reply.read((5 << 20) + 1)
                    if len(blob) <= 5 << 20:
                        db.execute("INSERT OR IGNORE INTO images VALUES(?,?)", (src, blob))
                        db.commit()
                except OSError:
                    continue
        images = []
        for src in json.loads(cached[2]):
            result = db.execute("SELECT data FROM images WHERE url=?", (src,)).fetchone()
            if result:
                images.append((src, result[0]))
        return row, concert, cached[1], images
    finally:
        db.close()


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


def show(app, article):
    row, concert, body, images = article
    heading = title(row, concert)
    w = app.dialog("Concert info" if concert else "Recording info")
    w.geometry("780x610")
    actions = ttk.Frame(w)
    actions.pack(side="bottom", fill="x", pady=(10, 0))

    def export():
        path = filedialog.asksaveasfilename(parent=w, defaultextension=".md", initialfile=heading.replace("/", " - ") + ".md")
        if path:
            Path(path).write_text(f"# {heading}\n\n{body}\n\n{url(row, concert)}\n", "utf8")

    def refresh():
        w.destroy()
        app.read_by_row(row, concert, True)

    for label, fn in [("Save Markdown…", export), ("Open page", lambda: webbrowser.open(url(row, concert))),
                      ("Refresh", refresh), ("Close", w.destroy)]:
        ttk.Button(actions, text=label, command=fn).pack(side="left", padx=4)
    text = tk.Text(w, wrap="word", padx=20, pady=16, background=app.paper, foreground=app.ink,
                   font=("Helvetica", 12), relief="flat", spacing2=3)
    bar = ttk.Scrollbar(w, command=text.yview)
    text.configure(yscrollcommand=bar.set)
    bar.pack(side="right", fill="y")
    text.pack(fill="both", expand=True)
    text.tag_configure("title", font=("Helvetica", 17, "bold"), spacing3=14)
    text.tag_configure("heading", font=("Helvetica", 14, "bold"), spacing1=10, spacing3=8)
    text.insert("end", heading + "\n", "title")
    text.photos = []

    def display(i=0):
        if not w.winfo_exists():
            return
        if i >= len(images):
            return
        src, blob = images[i]
        try:
            pic = photo(blob)
            scale = max(1, (pic.width()+169)//170, (pic.height()+130)//131)
            thumb = pic.subsample(scale)
            text.photos.append(thumb)
            def enlarge():
                dialog = app.dialog("Image", w)
                def save():
                    path = filedialog.asksaveasfilename(parent=dialog, initialfile=Path(urlsplit(src).path).name)
                    if path:
                        Path(path).write_bytes(blob)
                ttk.Button(dialog, text="Save image…", command=save).pack(side="bottom", pady=6)
                ttk.Label(dialog, image=pic).pack()
            button = ttk.Button(text, image=thumb, command=enlarge)
            text.configure(state="normal")
            text.window_create("gallery", window=button, padx=4, pady=5)
            text.configure(state="disabled")
        except (OSError, ImportError, tk.TclError, subprocess.SubprocessError, ValueError):
            pass
        w.after(10, display, i+1)
    text.mark_set("gallery", "end-1c")
    text.mark_gravity("gallery", "left")
    if images:
        text.insert("end", "\n\n")
    for line in body.split("\n\n"):
        if line.startswith("## "):
            text.insert("end", line[3:] + "\n", "heading")
        else:
            text.insert("end", line + "\n\n")
    text.configure(state="disabled")
    w.after_idle(display)


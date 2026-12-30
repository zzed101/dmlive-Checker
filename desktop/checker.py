"""dmlive Checker for macOS and Linux."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import re
import sys
import time
import subprocess
import tkinter as tk
from tkinter import ttk
import webbrowser
from urllib.parse import unquote, urlsplit

import features
import reader
import library_core as core
import preferences
import transfers
from widgets import Style, Grid, Combo, MOD, MAC, button, label, rule, place, entry, popup, switch_page

APP = "dmlive Checker"
HOME = Path.home()
STORE = HOME / ("Library/Application Support" if MAC else ".local/share") / APP
STATE = STORE / "collection.json"
COLUMNS = {"Status":112, "Recording":170, "ZIP package":132, "Tour":142, "File format":88,
           "Recording type":108, "Codec":94, "Source format":162, "Quality":138, "Zipped size":109, "Unzipped size":119}
DEFAULT = ["Status", "Recording", "Tour", "Recording type", "File format", "ZIP package"]
FILTERS = [
    ("Tour", "All tours", 14, 47, 270), ("File format", "All file formats", 294, 47, 142),
    ("Recording type", "All recording types", 446, 47, 166), ("Codec", "All codecs", 294, 80, 142),
    ("Source format", "All source formats", 14, 80, 270), ("Quality", "All quality levels", 446, 80, 166),
    ("Size band", "All ZIP sizes", 622, 80, 128)]
MODES = ["All packages", "Missing", "New releases", "On disk", "ZIP", "Folder", "In queue"]


class Checker:
    def __init__(self, win, smoke):
        self.win, self.store = win, STORE
        self.pool = ThreadPoolExecutor(max_workers=1)
        self.reading = False
        self.reader_pool = ThreadPoolExecutor(max_workers=1)
        self.archive_pool = ThreadPoolExecutor(max_workers=1)
        self.bulk = None
        self.extracting = False
        self.offline = reader.Offline()
        self.busy = False
        win.title(f"{APP} {core.VERSION}")
        win.geometry("1160x660")
        win.minsize(854, 496)
        win.protocol("WM_DELETE_WINDOW", self.close)
        self.opts = {"root": str(HOME / "Downloads/DM Live"), "routes": {}, "updates": True,
                     "queue": [], "job_options": {}, "unread": [], "theme": "System"}
        self.records, self.found, self.sizes = {}, {}, {}
        self.persist = smoke is False
        if self.persist and STATE.exists():
            data = json.loads(STATE.read_text("utf8"))
            self.opts.update(data["settings"])
            self.records = data["records"]
        self.skin = Style(win)
        self.theme()
        source = (core.BASE if core.BASE == core.DATA else core.BASE.parent / "assets") / "mark.png"
        self.logo = tk.PhotoImage(file=str(source)).zoom(2).subsample(3)
        win.iconphoto(True, self.logo)
        place(ttk.Label(win, image=self.logo, anchor="center", padding=0, borderwidth=0), 6, 1, 46, 46)
        self.tabs = [button(win, "", lambda i=i: self.show(i), 56+164*i, 1, 164, "tab", 47) for i in range(2)]
        self.check_btn = button(win, "Check now", self.check, -352, 10, 106)
        button(win, "Add link…", self.add_link, -236, 10, 106)
        button(win, "Settings", self.settings, -120, 10, 106)
        rule(win, 48, 0)
        rule(win, -30, 0)
        self.status = tk.StringVar()
        report = label(win, self.status, 12, -27, -24, "muted")
        report.configure(cursor="hand2", takefocus=True)
        for key in ("<Button-1>", "<Return>"):
            report.bind(key, lambda _: preferences.report(self))
        self.pages = [place(ttk.Frame(win), 0, 49, 0, -79) for i in range(2)]
        self.queue = transfers.Queue(self, self.pages[1])
        page = self.pages[0]
        self.mode = tk.StringVar(value=MODES[0])
        self.query, self.summary = tk.StringVar(), tk.StringVar()
        self.filters, self.facets = {}, {}
        self.expanded = False
        self.sort = (None, False)
        Combo(page, self.mode, MODES, None, 14, 12, 134)
        self.search = entry(page, self.query, 158, 12, -654, 24, "Search by date, venue, source or ZIP name")
        self.filter_btn = button(page, "Filters", self.filter_dialog, -486, 11, 94, height=26)
        label(page, self.summary, -384, 11, 371, "muted", 24, "e")
        for col, any_value, x, y, width in FILTERS:
            var = tk.StringVar(value=any_value)
            self.facets[col] = Combo(page, var, [any_value], self.apply_filters, x, y, width)
        self.clear = button(page, "Clear filters", lambda: self.apply_filters(True), 622, 46, 128, height=26)
        layout = self.opts.setdefault("catalog_layout", {})
        if self.opts.get("columns") and "visible" not in layout:
            layout.update(visible=self.opts["columns"], widths=self.opts.get("widths", {}))
        self.table = Grid(page, COLUMNS, DEFAULT, layout, {"Recording":5, "ZIP package":4, "Tour":2}, "catalog")
        self.table.sort, self.table.context, self.table.changed = self.order, self.menu, self.selected
        self.table.enter = self.open_page
        self.download_btn = button(page, "Download", self.download, 14, -41, 120, "primary")
        self.page_btn = button(page, "Open page", self.open_page, 144, -41, 120)
        self.folder_btn = button(page, "Show folder", self.open_folder, 274, -41, 120)
        button(page, "Find and extract ZIPs…", self.find_zips, 404, -41, 168)
        self.seen = button(page, "Mark all seen", self.mark_seen, -272, -41, 124)
        button(page, "Rescan folder", self.rescan, -138, -41, 124)
        self.layout_filters()
        self.show(0)
        self.render()
        for v in (self.mode, self.query):
            v.trace_add("write", self.render)
        win.bind("<F5>", lambda _: self.check())
        win.bind("<"+MOD+"-f>", lambda _: (self.show(0), self.search.focus_set(), self.search.selection_range(0, "end")))
        win.bind("<Control-Tab>", lambda _: self.show(1-self.current))
        self.table.canvas.bind("<"+MOD+"-c>", lambda _: self.copy_links())
        if smoke is None:
            return
        if smoke:
            win.after(150, self.close)
        else:
            win.after(80, self.settings if not STATE.exists() else self.check)
            win.after(12000, self.auto_update)
            self.schedule()
            self.offline_status()

    def offline_status(self):
        progress = self.offline.progress
        if progress and progress != getattr(self, "_last_progress", "") and not self.busy:
            self._last_progress = progress
            self.status.set("Offline Reader    ·    " + progress)
        self.win.after(1500, self.offline_status)

    def theme(self, mode=None):
        self.skin.apply(mode or self.opts["theme"])
        self.paper, self.ink = self.skin.paper, self.skin.ink

    def show(self, index):
        self.current = index
        switch_page(self.pages, self.pages[index])
        for i, tab in enumerate(self.tabs):
            tab.change(active=i == index)
        if hasattr(self, "table"):
            (self.table if index == 0 else self.queue.table).canvas.focus_set()

    def layout_filters(self):
        for col, _, x, y, width in FILTERS:
            if self.expanded:
                place(self.facets[col], x, y, width, 25)
            else:
                self.facets[col].place_forget()
        if self.expanded:
            place(self.clear, 622, 46, 128, 26)
        else:
            self.clear.place_forget()
        offset = 115 if self.expanded else 47
        place(self.table, 0, offset, 0, -offset-53)

    def filter_dialog(self):
        self.expanded = not self.expanded
        self.layout_filters()
        self.render()

    def apply_filters(self, clear=False):
        self.filters = {} if clear else {c:self.facets[c].var.get() for c, a, *_ in FILTERS if self.facets[c].var.get() != a}
        self.render()

    def order(self, col):
        self.sort = col, self.sort[0] == col and not self.sort[1]
        self.render()

    def mark_seen(self):
        self.opts["unread"] = []
        self.save()
        self.render()

    def values(self, name, queue, unread):
        title = self.records[name][0]
        paths = self.found.get(name, [])
        types = {("ZIP" if p.name == name else "Folder") for p in paths}
        status = " + ".join(sorted(types)) or ("In queue" if name in queue else "Missing")
        if name in unread:
            status = "New · " + status
        display = re.sub(r"^(\d{4}-\d\d-\d\d) (.+)/Source (\d+)", r"\1  ·  S\3  ·  \2", title)
        kind, media, codec, quality = features.properties(name)
        zipped = self.opts.get("zip_bytes", {}).get(name)
        return {"Status":status, "Recording":display, "ZIP package":name, "Tour":core.event(name,title)[0] or "Unknown",
                "Recording type":kind, "File format":media, "Codec":codec, "Quality":quality,
                "Source format":features.medium(name), "Size band":features.band(zipped),
                "Zipped size":features.size(zipped), "Unzipped size":features.size(self.sizes.get(name))}

    def render(self, *_):
        term, mode = self.query.get().strip().casefold(), self.mode.get()
        rows = []
        facets = {col:set() for col in self.facets}
        queue, unread = set(self.opts["queue"]), set(self.opts["unread"])
        for name in self.records:
            row = self.values(name, queue, unread)
            match = {"All packages":True, "On disk":name in self.found, "New releases":name in unread,
                     "In queue":name in queue, "Missing":name not in self.found and name not in queue,
                     "ZIP":"ZIP" in row["Status"], "Folder":"Folder" in row["Status"]}
            if not match.get(mode, True) or term not in " ".join(row.values()).casefold():
                continue
            mismatch = [k for k,v in self.filters.items() if row[k] != v]
            if not mismatch:
                rows.append(row)
            if self.expanded and len(mismatch) <= 1:
                for k in mismatch or facets:
                    facets[k].add(row[k])
        if self.expanded:
            for k, any_value, *_ in FILTERS:
                combo = self.facets[k]
                if k in self.filters:
                    facets[k].add(self.filters[k])
                combo.values = [any_value] + sorted(facets[k])
                combo.var.set(self.filters.get(k, any_value))
        col, reverse = self.sort
        if col:
            if col in ("Zipped size", "Unzipped size"):
                sizes = self.sizes if col == "Unzipped size" else self.opts.get("zip_bytes", {})
                rows.sort(key=lambda row: sizes.get(row["ZIP package"]) or -1, reverse=reverse)
            else:
                rows.sort(key=lambda row: row[col].casefold(), reverse=reverse)
        else:
            rows.sort(key=lambda r: (r["Status"].startswith("New"), r["Recording"][:10]), reverse=True)
        self.table.set_rows({row["ZIP package"]:row for row in rows},
                            "No matches. Try a different search or clear the filters." if self.records else "Waiting for the first index check…")
        self.tabs[0].change(caption=f"Recordings  {len(self.records):,}")
        count = len(self.filters)
        self.filter_btn.change(caption=("Filters" + (f" ({count})" if count else "") + ("  ▲" if self.expanded else "  ▼")),
                               kind="primary" if count else "normal")
        self.clear.change(enabled=bool(count))
        self.seen.change(enabled=bool(self.opts["unread"]))
        shown = f"{len(rows):,} shown    ·    " if term or count or mode != MODES[0] else ""
        self.summary.set(shown+f"{len(self.found):,} on disk    ·    {len(self.records)-len(self.found):,} missing    ·    {len(self.opts['unread']):,} new")
        self.queue.render()
        if not self.busy:
            self.status.set(self.opts.get("last", "Ready") + "    ·    " + str(self.root))

    def selected(self):
        names = self.table.selection()
        n = len([k for k in names if k not in self.found and k not in self.opts["queue"]])
        self.download_btn.change(enabled=n>0, caption=f"Download ({n})" if n>1 else "Download")
        self.page_btn.change(enabled=len(names)==1 and bool(self.records[names[0]][2]))
        self.folder_btn.change(enabled=len(names)==1 and names[0] in self.found)
        if "Unzipped size" in self.table.columns and not self.busy and self.found and not getattr(self,"measuring",False):
            pending = {n:paths for n,paths in self.found.items() if n not in self.sizes}
            if pending:
                self.measuring = True
                found = self.found
                task = self.pool.submit(features.folder_sizes, pending)
                def poll():
                    if not task.done():
                        self.win.after(250, poll)
                        return
                    self.measuring = False
                    if found is self.found:
                        self.sizes.update(task.result())
                    self.render()
                self.win.after(250, poll)

    def copy_links(self):
        self.copy("\n".join(self.records[n][1] for n in self.table.selection()))

    def copy(self, text):
        self.win.clipboard_clear()
        self.win.clipboard_append(text)

    def menu(self, event):
        names = self.table.selection()
        name = names[0]
        items = [("Download", self.download if self.download_btn.enabled else None),
                 ("Copy ZIP link", self.copy_links)]
        if len(names) == 1:
            row = self.records[name]
            items.extend([("", None), ("Read recording info", lambda: self.read(name, False)),
                          ("Read concert info", lambda: self.read(name, True)), ("", None),
                          ("Open recording page", self.open_page if row[2] else None),
                          ("Open concert page", lambda: webbrowser.open(reader.url(row, True))),
                          ("Show folder", self.open_folder if name in self.found else None)])
            tour = core.event(name, row[0])[0]
            if tour in self.opts["routes"]:
                items.append(("Open tour folder", lambda: self.open_path(self.root/self.opts["routes"][tour])))
        popup(self.win, items, event.x_root, event.y_root)

    @property
    def root(self):
        return Path(self.opts["root"]).resolve()

    def save(self):
        if not self.persist:
            return
        STORE.mkdir(parents=True, exist_ok=True)
        temp = STATE.with_suffix(".tmp")
        temp.write_text(json.dumps({"settings": self.opts, "records": self.records}), "utf8")
        temp.replace(STATE)

    def close(self):
        if self.busy or self.extracting:
            self.info("Wait for the current operation to finish.")
            return
        if self.queue.running:
            self.queue.confirm_exit()
            return
        self.offline.stop.set()
        self.queue.shutdown()
        if self.records:
            self.save()
        self.reader_pool.shutdown(wait=False, cancel_futures=True)
        self.archive_pool.shutdown(wait=False, cancel_futures=True)
        self.pool.shutdown(wait=False, cancel_futures=True)
        self.win.destroy()

    def run(self, text, work, done, silent=False):
        if self.busy:
            if not silent:
                self.info("Wait for the current operation to finish.")
            return
        self.busy = True
        self.check_btn.change(enabled=False)
        self.status.set(text)
        task = self.pool.submit(work)

        def poll():
            if not task.done():
                self.win.after(100, poll)
                return
            self.busy = False
            self.check_btn.change(enabled=True)
            self.render()
            try:
                done(task.result())
            except Exception as e:
                if not silent:
                    self.info(str(e))
                if text.startswith("Checking DM") and self.root.is_dir():
                    self.rescan()
        self.win.after(100, poll)

    def find_zips(self):
        if self.bulk and self.bulk.winfo_exists():
            self.bulk.deiconify()
            self.bulk.lift()
            return
        root, busy = self.root, set(self.queue.names)
        if not root.is_dir():
            self.info("Check the recording folder in Settings. If it is on an external drive, connect the drive and try again.")
            return
        self.run("Looking for ZIPs…", lambda: core.find_zips(root, busy),
                 lambda result: preferences.zip_review(self, root, result))

    def rescan(self):
        def done(found):
            self.found, self.sizes = found, {}
            self.render()
        self.run("Scanning…", lambda: core.scan(self.root, self.records.copy()), done)

    def check(self):
        snapshot = {name: self.records[name] for name in self.opts["queue"] if name in self.records}
        snapshot.update(self.opts.get("manual", {}))
        def done(result):
            records, found = result
            for name in set(self.opts["queue"]) | set(self.opts.get("manual", {})):
                if name in self.records:
                    records.setdefault(name, self.records[name])
            added = set(records)-set(self.records) if self.records else set()
            missing = (set(self.found)-set(found)) & set(records)
            self.opts["unread"] = sorted((set(self.opts["unread"]) | added) & set(records))
            self.opts["last"] = time.strftime("Last check  %Y-%m-%d  %H:%M")
            self.records, self.found, self.sizes = records, found, {}
            if self.persist:
                self.offline.start(self.store, records)
            self.save()
            self.render()
            if added and self.opts.get("notify_new", True):
                self.status.set(f"{len(added)} new releases    ·    "+self.status.get())
            if missing and self.opts.get("notify_missing", True):
                self.status.set(f"{len(missing)} newly missing    ·    "+self.status.get())
            if (added and self.opts.get("notify_new", True)) or (missing and self.opts.get("notify_missing", True)):
                self.win.bell()

        def fetch():
            records = core.catalogue()
            for name, row in snapshot.items():
                records.setdefault(name, row)
            return records, core.scan(self.root, records)
        self.run("Checking DM Live…", fetch, done)

    def schedule(self):
        if hasattr(self, "timer"):
            self.win.after_cancel(self.timer)
        self.timer = self.win.after(60000 * self.opts.get("minutes", 60), self.scheduled)

    def scheduled(self):
        if not self.busy and not self.win.grab_current():
            self.check()
        self.schedule()

    def open_page(self):
        if self.page_btn.enabled:
            webbrowser.open(reader.url(self.records[self.table.selection()[0]], False))

    def open_folder(self):
        if self.folder_btn.enabled:
            path = self.found[self.table.selection()[0]][0]
            self.open_path(path if path.is_dir() else path.parent)

    def open_path(self, path):
        subprocess.Popen(["open" if MAC else "xdg-open", str(path)])

    def download(self):
        self.queue.enqueue(self.table.selection())

    def preview(self, result, options=None):
        return preferences.review(self, result, options or self.opts)

    def dialog(self, title, owner=None, width=496, height=558, resize=False, modal=True):
        owner = owner or self.win.grab_current() or self.win
        w = tk.Toplevel(owner, background=self.skin.surface)
        w.withdraw()
        if modal:
            w.transient(owner)
        w.title(title+"  ·  "+APP)
        w.resizable(resize, resize)
        owner.update_idletasks()
        sw, sh = w.winfo_screenwidth(), w.winfo_screenheight()
        width, height = min(width,sw-14), min(height,sh-54)
        x = max(0, min(sw-width, owner.winfo_rootx()+(owner.winfo_width()-width)//2))
        y = max(26, min(sh-height-25, owner.winfo_rooty()+(owner.winfo_height()-height)//2))
        w.geometry(f"{width}x{height}+{x}+{y}")
        previous = self.win.grab_current()
        def restore(e):
            if e.widget == w and previous and previous.winfo_exists():
                previous.grab_set()
        w.bind("<Destroy>", restore)
        w.bind("<Escape>", lambda _: w.destroy())
        w.deiconify()
        if modal:
            w.grab_set()
        return w

    def info(self, text):
        w = self.dialog("dmlive Checker", width=460, height=180)
        place(ttk.Label(w, text=text, wraplength=420), 20, 10, 420, 108)
        button(w, "Close", w.destroy, 320, 132, 120, "primary").focus_set()

    def open_article(self, work, done):
        # A slow index request must not block cached articles on startup.
        if self.reading:
            return
        self.reading = True
        future = self.reader_pool.submit(work)
        def poll():
            if not future.done():
                self.win.after(70, poll)
                return
            self.reading = False
            try:
                result = future.result()
            except Exception as exc:
                self.info(str(exc))
                return
            done(result)
        self.win.after(50, poll)

    def read(self, name, concert):
        self.read_by_row(self.records[name], concert)

    def read_by_row(self, row, concert, refresh=False):
        self.open_article(lambda: reader.fetch(self.store, row, concert, refresh),
                 lambda article: reader.show(self, article))

    def settings(self):
        if self.extracting:
            return self.info("Finish extraction before changing collection settings.")
        if self.bulk and self.bulk.winfo_exists():
            self.bulk.destroy()
        return preferences.settings(self)

    def add_link(self):
        w = self.dialog("Add link", width=550, height=154)
        link = tk.StringVar()
        label(w, "HTTPS ZIP link or DM Live recording page", 16, 10, 516, "bold")
        edit = entry(w, link, 18, 42, 514)
        label(w, "A source page lets you choose which packages to queue.", 18, 70, 514, "muted")

        def submit():
            if self.busy:
                self.info("Please wait for the current operation to finish.")
                return
            value = link.get().strip()
            try:
                name = core.filename(value)
            except ValueError:
                parsed = urlsplit(value)
                if parsed.scheme != "https" or parsed.netloc != "dmlive.wiki":
                    self.info("Enter a DM Live recording page or package URL.")
                    return
                title = unquote(parsed.path.removeprefix("/wiki/")).replace("_"," ")
                choices = [n for n, row in self.records.items() if row[0] == title or reader.url(row,False) == value]
                if not choices:
                    self.info("No indexed packages for this source. Run Check now first.")
                    return
                self.apply_filters(True)
                self.mode.set("All packages")
                self.query.set("")
                self.table.selection_set(choices)
                self.table.start = self.table.keys.index(self.table.selection()[0])
                self.show(0)
                w.destroy()
                return
            self.records.setdefault(name, [name, value, ""])
            self.opts.setdefault("manual", {})[name] = self.records[name]
            w.destroy()
            self.queue.enqueue([name])
        button(w, "Add to queue", submit, 284, 107, 120, "primary")
        button(w, "Cancel", w.destroy, 412, 107, 120)
        edit.bind("<Return>", lambda _: submit())
        edit.focus_set()

    def auto_update(self):
        if self.busy or self.win.grab_current():
            self.win.after(60000, self.auto_update)
            return
        if self.opts["updates"]:
            self.update(False)
        self.win.after(86400000, self.auto_update)

    def update(self, manual):
        def done(version):
            if not version:
                if manual:
                    self.info("You have the latest version.")
                return
            if not manual and version == self.opts.get("skip"):
                return
            w = self.dialog("Software update", width=468, height=164)
            label(w, f"dmlive Checker {version} is available", 20, 14, 428, "bold")
            label(w, "Open the GitHub release to download the installer.", 20, 45, 428)
            def skip():
                self.opts["skip"] = version
                self.save()
                w.destroy()
            for i, (caption, fn) in enumerate([("Update", lambda: (w.destroy(), webbrowser.open(core.REPO+"/releases/tag/v"+version))),
                                               ("Skip this version", skip), ("Later", w.destroy)]):
                button(w, caption, fn, 20+i*145, 116, 137, "primary" if not i else "normal")
        self.run("Checking for updates…", core.latest, done, not manual)


if __name__ == "__main__":
    root = tk.Tk()
    Checker(root, "--smoke" in sys.argv)
    if "--minimized" in sys.argv and STATE.exists():
        root.iconify()
    root.mainloop()

"""dmlive Checker for macOS and Linux."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import re
import time
import threading
import features
import reader
from tkinter import simpledialog
import subprocess
import sys
import tkinter as tk
from tkinter import filedialog, messagebox, ttk
import webbrowser
import library_core as core

APP = "dmlive Checker"
HOME = Path.home()
STORE = HOME / ("Library/Application Support" if sys.platform == "darwin" else ".local/share") / APP
STATE = STORE / "collection.json"


class Checker:
    def __init__(self, win, smoke):
        self.win = win
        self.pool = ThreadPoolExecutor(max_workers=1)
        self.busy = False
        self.win.title(f"{APP} {core.VERSION}")
        self.win.geometry("1160x655")
        self.win.minsize(940, 470)
        self.win.protocol("WM_DELETE_WINDOW", self.close)
        self.opts = {"root": str(HOME / "Downloads/DM Live"), "routes": {}, "updates": True}
        self.records, self.found = {}, {}
        self.persist = smoke is False
        if self.persist and STATE.exists():
            data = json.loads(STATE.read_text("utf8"))
            self.opts.update(data["settings"])
            self.records = data["records"]
        self.opts.setdefault("theme", "System")
        self.opts.setdefault("queue", [])
        self.opts.setdefault("job_options", {})
        self.opts.setdefault("unread", [])
        self.theme()
        self.logo = tk.PhotoImage(file=str((core.BASE if core.BASE == core.DATA else core.BASE.parent / "assets") / "mark.png")).subsample(2)
        win.iconphoto(True, self.logo)
        top = ttk.Frame(win, padding=(12, 7))
        top.pack(fill="x")
        ttk.Label(top, image=self.logo).pack(side="left", padx=(0, 9))
        self.pages = [ttk.Frame(win), ttk.Frame(win)]
        self.tabs = []
        for i in range(2):
            b = ttk.Button(top, command=lambda i=i: self.show(i))
            b.pack(side="left", padx=2)
            self.tabs.append(b)
        for text, action in [("Settings…", self.settings), ("Add link…", self.add_link), ("Check now", self.check)]:
            ttk.Button(top, text=text, command=action).pack(side="right", padx=3)
        page, downloads = self.pages
        top = ttk.Frame(page, padding=(12, 7))
        top.pack(fill="x")
        self.mode = tk.StringVar(value="All packages")
        self.query = tk.StringVar()
        ttk.Combobox(top, state="readonly", width=14, textvariable=self.mode,
                     values=["All packages", "Missing", "ZIP", "Folder", "New"]).pack(side="left")
        ttk.Entry(top, textvariable=self.query).pack(side="left", fill="x", expand=True, padx=8)
        self.filters = {}
        self.filter_btn = ttk.Button(top, text="Filters…", command=self.filter_dialog)
        self.filter_btn.pack(side="left")
        self.summary = tk.StringVar()
        ttk.Label(top, textvariable=self.summary).pack(side="right", padx=(12, 0))
        for v in (self.mode, self.query):
            v.trace_add("write", self.render)
        bottom = ttk.Frame(page, padding=10)
        bottom.pack(side="bottom", fill="x")
        for text, action in [("Download", self.download), ("Open page", self.open_page),
                             ("Show folder", self.open_folder), ("Review moves…", self.review)]:
            ttk.Button(bottom, text=text, command=action).pack(side="left", padx=3)
        ttk.Button(bottom, text="Rescan folder", command=self.rescan).pack(side="right", padx=3)
        ttk.Button(bottom, text="Mark all seen", command=self.mark_seen).pack(side="right", padx=3)
        self.status = tk.StringVar()
        ttk.Label(win, textvariable=self.status, padding=(14, 4), anchor="w").pack(side="bottom", fill="x")
        self.table = self.grid(page, features.COLUMNS)
        self.sort = (None, False)
        self.drag = None
        self.table.bind("<ButtonPress-1>", self.press)
        self.table.bind("<ButtonRelease-1>", self.release)
        self.visible = self.opts.get("columns") or list(features.COLUMNS)[:4]
        for col in features.COLUMNS:
            self.table.heading(col, command=lambda col=col: self.order(col))
            if col in self.opts.get("widths", {}):
                self.table.column(col, width=self.opts["widths"][col])
        self.layout_columns()
        self.table.bind("<Double-1>", lambda e: self.open_page() if self.table.identify_row(e.y) else None)
        for key in ["<Button-3>", "<Control-Button-1>", "<Button-2>"] if sys.platform == "darwin" else ["<Button-3>"]:
            self.table.bind(key, self.menu)
        self.paused = threading.Event()
        self.stop = threading.Event()
        if self.opts["queue"]:
            self.paused.set()
        self.active = None
        self.progress = ""
        self.error = ""
        controls = ttk.Frame(downloads, padding=10)
        controls.pack(side="bottom", fill="x")
        for text, action in [("Resume", self.resume), ("Pause", self.paused.set), ("Remove selected", self.remove_jobs)]:
            ttk.Button(controls, text=text, command=action).pack(side="left", padx=4)
        self.jobs = self.grid(downloads, {"Status": 135, "ZIP package": 490, "Progress": 280})
        self.show(0)
        self.render()
        if smoke is None:
            return
        if smoke:
            win.after(150, self.close)
        else:
            win.after(50, self.settings if not STATE.exists() else self.check)
            win.after(12000, self.auto_update)
            win.after(60000 * self.opts.get("minutes", 60), self.scheduled)

    def theme(self):
        mode = self.opts["theme"]
        if mode == "System":
            try:
                cmd = (["defaults", "read", "-g", "AppleInterfaceStyle"] if sys.platform == "darwin"
                       else ["gsettings", "get", "org.gnome.desktop.interface", "color-scheme"])
                mode = "Dark" if "dark" in subprocess.check_output(cmd, stderr=subprocess.DEVNULL, timeout=1).decode().lower() else "Light"
            except (OSError, subprocess.SubprocessError):
                mode = "Light"
        dark = mode == "Dark"
        self.bg, self.paper, self.stripe, self.ink, self.button, self.line, self.accent = (
            ("#26252b", "#19191c", "#222126", "#f4f3fa", "#35343b", "#48474f", "#654484")
            if dark else ("#f4f3f7", "#ffffff", "#f5f3fa", "#201e28", "#fefefe", "#dad6e2", "#73459a"))
        self.win.configure(bg=self.bg)
        style = ttk.Style()
        style.theme_use("clam")
        style.configure(".", background=self.bg, foreground=self.ink, fieldbackground=self.paper,
                        bordercolor=self.line, lightcolor=self.line, darkcolor=self.line,
                        troughcolor=self.paper, arrowcolor=self.ink, selectbackground=self.accent,
                        selectforeground="white", insertcolor=self.ink)
        style.configure("TCheckbutton", indicatorbackground=self.paper, indicatorforeground=self.ink,
                        indicatormargin=(1, 2, 6, 2))
        style.configure("TButton", padding=(9, 5), background=self.button)
        style.configure("Active.TButton", background=self.accent, foreground="white")
        style.configure("Treeview", background=self.paper, rowheight=25)
        style.configure("Treeview.Heading", padding=(6, 5), background=self.button)
        for widget in ("TButton", "Treeview.Heading", "TCheckbutton", "TCombobox", "TScrollbar"):
            style.map(widget, background=[("active", self.accent), ("pressed", self.accent)],
                      foreground=[("disabled", "#88868f"), ("active", "white")])
        style.map("TCombobox", fieldbackground=[("readonly", self.paper)], foreground=[("readonly", self.ink)])
        style.map("Treeview", background=[("selected", self.accent)], foreground=[("selected", "white")])
        style.map("TCheckbutton", indicatorbackground=[("selected", self.accent), ("!selected", self.paper)],
                  indicatorforeground=[("selected", "white")], foreground=[("disabled", "#88868f")],
                  background=[("active", self.bg)])
        for option, color in [("background", self.paper), ("foreground", self.ink),
                              ("selectBackground", self.accent), ("selectForeground", "white")]:
            self.win.option_add("*Listbox." + option, color)
            self.win.option_add("*Menu." + option, color)

    def grid(self, parent, columns):
        frame = ttk.Frame(parent)
        frame.pack(fill="both", expand=True)
        table = ttk.Treeview(frame, columns=list(columns), show="headings", selectmode="extended")
        for name, width in columns.items():
            table.heading(name, text=name, anchor="w")
            table.column(name, width=width, minwidth=70, stretch=False, anchor="w")
        for orient, side, fill, fn, key in [("vertical", "right", "y", table.yview, "yscrollcommand"),
                                           ("horizontal", "bottom", "x", table.xview, "xscrollcommand")]:
            bar = ttk.Scrollbar(frame, orient=orient, command=fn)
            table[key] = bar.set
            bar.pack(side=side, fill=fill)
        table.pack(fill="both", expand=True)
        last = list(columns)[-1]
        table.column(last, stretch=True, minwidth=min(330, columns[last]))
        table.tag_configure("odd", background=self.stripe)
        table.bind("<Command-a>" if sys.platform == "darwin" else "<Control-a>",
                   lambda _: table.selection_set(table.get_children()))
        return table

    def show(self, index):
        for i, page in enumerate(self.pages):
            page.pack_forget()
            self.tabs[i].configure(style="Active.TButton" if i == index else "TButton")
        self.pages[index].pack(fill="both", expand=True)

    def layout_columns(self):
        for col in features.COLUMNS:
            last = col == self.visible[-1]
            self.table.column(col, stretch=last, minwidth=min(features.COLUMNS[col], 300) if last else 70)
        self.table["displaycolumns"] = self.visible

    def press(self, event):
        self.drag = self.table.identify_column(event.x) if self.table.identify_region(event.x, event.y) == "heading" else None

    def release(self, event):
        origin, self.drag = self.drag, None
        dest = self.table.identify_column(event.x)
        if origin and dest and origin != dest and self.table.identify_region(event.x, event.y) == "heading":
            self.visible.insert(int(dest[1:])-1, self.visible.pop(int(origin[1:])-1))
            self.layout_columns()
            self.opts["columns"] = self.visible
            self.save()

    def menu(self, event):
        menu = tk.Menu(self.win, tearoff=False)
        if self.table.identify_region(event.x, event.y) == "heading":
            self.colvars = {}
            def toggle(col):
                if col in self.visible:
                    if len(self.visible) == 1:
                        return
                    self.visible.remove(col)
                else:
                    self.visible.append(col)
                self.layout_columns()
                self.opts["columns"] = self.visible
                self.save()
            for col in features.COLUMNS:
                self.colvars[col] = tk.BooleanVar(value=col in self.visible)
                menu.add_checkbutton(label=col, variable=self.colvars[col], command=lambda c=col: toggle(c))
        else:
            item = self.table.identify_row(event.y)
            if not item:
                return
            if item not in self.table.selection():
                self.table.selection_set(item)
            for label, fn in [("Download", self.download), ("Show folder", self.open_folder), (None, None),
                              ("Read recording info", lambda: self.read(item, False)),
                              ("Read concert info", lambda: self.read(item, True)), (None, None),
                              ("Open recording page", self.open_page),
                              ("Open concert page", lambda: webbrowser.open(reader.url(self.records[item], True)))]:
                if label:
                    menu.add_command(label=label, command=fn)
                else:
                    menu.add_separator()
        menu.tk_popup(event.x_root, event.y_root)
        return "break"

    def add_link(self):
        if self.busy:
            messagebox.showinfo(APP, "Wait for the current operation to finish.")
            return
        link = simpledialog.askstring("Add link", "Direct DM Live ZIP URL", parent=self.win)
        if link:
            try:
                name = core.filename(link.strip())
            except ValueError as exc:
                messagebox.showerror(APP, str(exc))
                return
            self.records.setdefault(name, [name, link.strip(), ""])
            self.opts.setdefault("manual", {})[name] = self.records[name]
            self.save()
            self.filters.clear()
            self.mode.set("All packages")
            self.query.set(name)
            self.table.selection_set(name)

    def filter_dialog(self):
        w = self.dialog("Filters")
        inputs = {}
        for index, col in enumerate(features.COLUMNS):
            if index < 2 or index == 3:
                continue
            values = {self.values(n)[index] for n in self.records}
            ttk.Label(w, text=col).pack(anchor="w")
            b = ttk.Combobox(w, width=42, values=["All"] + sorted(values), state="readonly")
            b.set(self.filters.get(col, "All"))
            b.pack(pady=(2, 8))
            inputs[col] = b
        def apply(clear=False):
            self.filters = {} if clear else {k: b.get() for k, b in inputs.items() if b.get() != "All"}
            self.render()
            w.destroy()
        ttk.Button(w, text="Reset", command=lambda: apply(True)).pack(side="left")
        ttk.Button(w, text="Apply", command=apply).pack(side="right")

    def order(self, col):
        self.sort = col, self.sort[0] == col and not self.sort[1]
        self.render()

    def mark_seen(self):
        self.opts["unread"] = []
        self.save()
        self.render()

    def values(self, name):
        title = self.records[name][0]
        paths = self.found.get(name, [])
        types = {("ZIP" if p.name == name else "Folder") for p in paths} or {"Missing"}
        status = ("New · " if name in self.opts["unread"] else "") + " + ".join(sorted(types))
        display = re.sub(r"^(\d{4}-\d\d-\d\d) (.+)/Source (\d+)", r"\1 · S\3 · \2", title)
        return (status, display, core.event(name, title)[0] or "—", name, *features.properties(name))

    def render(self, *_):
        chosen = self.table.selection()
        self.table.delete(*self.table.get_children())
        term, mode = self.query.get().casefold(), self.mode.get()
        rows = []
        cols = list(features.COLUMNS)
        for name in self.records:
            values = self.values(name)
            if mode != "All packages" and mode not in values[0]:
                continue
            if all(values[cols.index(k)] == v for k, v in self.filters.items()) and term in " ".join(values).casefold():
                rows.append(values)
        col, reverse = self.sort
        if col:
            rows.sort(key=lambda row: row[cols.index(col)].casefold(), reverse=reverse)
        for i, values in enumerate(rows):
            self.table.insert("", "end", iid=values[3], values=values, tags=("odd",) if i % 2 else ())
        self.table.selection_set([n for n in chosen if self.table.exists(n)])
        if self.table.selection():
            self.table.see(self.table.selection()[0])
        self.tabs[0].configure(text=f"Recordings   {len(self.records):,}")
        count = len(self.filters)
        self.filter_btn.configure(text=f"Filters ({count})…" if count else "Filters…")
        self.summary.set(f"{len(self.found)} on disk    ·    {len(self.records)-len(self.found)} missing    ·    {len(self.opts['unread'])} new")
        self.render_jobs()
        if not self.busy:
            self.status.set(f"{len(rows)} recordings shown")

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
        if self.busy:
            if self.active and messagebox.askyesno(APP, "Stop the transfer and exit? This file will restart when you resume the queue."):
                self.stop.set()
                self.paused.clear()
                self.exiting = True
                self.status.set("Waiting for the transfer to stop…")
            elif not self.active:
                messagebox.showinfo(APP, "Wait for the current operation to finish.")
            return
        if self.records and self.persist:
            self.opts["widths"] = {c: self.table.column(c, "width") for c in features.COLUMNS}
            self.save()
        self.pool.shutdown(wait=False)
        self.win.destroy()

    def run(self, text, work, done, silent=False):
        if self.busy:
            if not silent:
                messagebox.showinfo(APP, "Wait for the current operation to finish.")
            return
        self.busy = True
        self.status.set(text)
        task = self.pool.submit(work)

        def poll():
            if self.active:
                self.render_jobs()
            if not task.done():
                self.win.after(120, poll)
                return
            self.busy = False
            self.render()
            try:
                done(task.result())
            except Exception as e:
                if not silent:
                    messagebox.showerror(APP, str(e))
                if text.startswith(("Downloading", "Moving", "Checking DM")):
                    self.rescan()
        self.win.after(120, poll)

    def rescan(self):
        def done(found):
            self.found = found
            self.render()
        self.run("Scanning…", lambda: core.scan(self.root, self.records), done)

    def check(self):
        if self.busy:
            messagebox.showinfo(APP, "Wait for the current operation to finish.")
            return
        snapshot = {name: self.records[name] for name in self.opts["queue"] if name in self.records}
        snapshot.update(self.opts.get("manual", {}))
        def done(result):
            records, self.found = result
            if self.records:
                added = set(records) - set(self.records)
                self.opts["unread"] = sorted((set(self.opts["unread"]) | added) & set(records))
            self.records = records
            self.save()
            self.render()

        def fetch():
            records = core.catalogue()
            for name, row in snapshot.items():
                records.setdefault(name, row)
            return records, core.scan(self.root, records)
        self.run("Checking DM Live…", fetch, done)

    def scheduled(self):
        if not self.busy and not self.win.grab_current():
            self.check()
        self.win.after(60000 * self.opts.get("minutes", 60), self.scheduled)

    def open_page(self):
        for name in self.table.selection()[:1]:
            page = self.records[name][2]
            if page.isdigit():
                webbrowser.open(core.WIKI + "/w/index.php?curid=" + page)
            else:
                messagebox.showinfo(APP, "No wiki article is linked to this ZIP yet.")

    def open_folder(self):
        path = self.root
        for name in self.table.selection()[:1]:
            if name in self.found:
                path = self.found[name][0]
                if path.name == name:
                    path = path.parent
        subprocess.Popen(["open" if sys.platform == "darwin" else "xdg-open", str(path)])

    def render_jobs(self):
        queue = self.opts["queue"]
        self.tabs[1].configure(text=f"Downloads   {len(queue)}")
        for item in self.jobs.get_children():
            if item not in queue:
                self.jobs.delete(item)
        for i, name in enumerate(queue):
            active = name == self.active
            state = "Paused" if self.paused.is_set() else "Downloading" if active else "Queued"
            values = (state, name, self.progress if active else self.error if i == 0 else "")
            if self.jobs.exists(name):
                self.jobs.item(name, values=values)
            else:
                self.jobs.insert("", "end", iid=name, values=values, tags=("odd",) if i % 2 else ())

    def download(self):
        queue = self.opts["queue"]
        for name in self.table.selection():
            if name not in queue and name not in self.found:
                queue.append(name)
                self.opts["job_options"][name] = {k: self.opts.get(k) for k in
                    ("extract", "delete", "tour", "concert", "routes", "pattern")}
        if not queue:
            messagebox.showinfo(APP, "Select a missing recording first.")
            return
        self.save()
        if self.busy and not self.active:
            self.paused.set()
        self.render_jobs()
        self.show(1)
        if not self.busy and not self.paused.is_set():
            self.resume()

    def remove_jobs(self):
        for name in self.jobs.selection():
            if name == self.active:
                self.stop.set()
                self.paused.clear()
            else:
                self.opts["queue"].remove(name)
                self.opts["job_options"].pop(name, None)
        self.save()
        self.render_jobs()

    def resume(self):
        self.paused.clear()
        if self.busy or not self.opts["queue"]:
            return
        self.stop.clear()
        name = self.active = self.opts["queue"][0]
        self.error = self.progress = ""
        self.render_jobs()

        def progress(size, total):
            self.progress = f"{size / 1048576:.1f} MB" + (f"   ·   {size/total:.0%}" if total else "")
            while self.paused.is_set():
                time.sleep(0.1)
            if self.stop.is_set():
                raise InterruptedError("Stopped")

        def work():
            try:
                if name not in core.scan(self.root, self.records):
                    options = self.opts["job_options"].get(name, self.opts)
                    core.download(self.root, name, self.records[name], options, progress)
                return core.scan(self.root, self.records), ""
            except Exception as exc:
                return None, str(exc)

        def finish(result):
            found, self.error = result
            self.active = None
            if getattr(self, "exiting", False):
                self.close()
                return
            if self.stop.is_set() and self.error == "Stopped":
                self.opts["queue"].remove(name)
                self.opts["job_options"].pop(name, None)
                self.error = ""
                self.save()
            elif self.error:
                self.paused.set()
                messagebox.showerror("Download paused", self.error)
            else:
                self.found = found
                self.opts["queue"].remove(name)
                self.opts["job_options"].pop(name, None)
                self.save()
            self.render()
            if not self.paused.is_set():
                self.resume()
        self.run("Downloading " + name, work, finish)

    def review(self):
        if not (self.opts.get("tour") or self.opts.get("concert")):
            messagebox.showinfo(APP, "Enable tour or concert folders in Settings first.")
            return
        self.run("Scanning…", lambda: core.preview(self.root, self.records, self.opts), self.preview)

    def preview(self, result):
        moves, skipped = result
        w = self.dialog("Review moves")
        w.geometry("1080x540")
        w.minsize(750, 360)
        heading = ttk.Label(w)
        heading.pack(anchor="w", pady=(0, 9))
        buttons = ttk.Frame(w)
        buttons.pack(side="bottom", fill="x", pady=(12, 0))
        detail = ttk.Label(w, wraplength=870)
        detail.pack(side="bottom", fill="x", pady=(8, 0))
        table = self.grid(w, {"Type": 84, "Recording": 308, "Current folder": 200, "Destination": 424})

        def refresh(message=""):
            table.delete(*table.get_children())
            heading.configure(text=f"{message}{len(moves)} to move    ·    {len(skipped)} skipped")
            for i, (name, src, dst, _) in enumerate(moves):
                kind = "Folder" if src.is_dir() else "ZIP"
                if src.name not in (name, name[:-4]):
                    kind = "By date"
                table.insert("", "end", iid=str(i), values=(kind, src.name, str(src.parent.relative_to(self.root)) if src.parent != self.root else "Recording folder",
                             str(dst.parent.relative_to(self.root))), tags=("odd",) if i % 2 else ())
            for i, reason in enumerate(skipped):
                table.insert("", "end", iid=f"s{i}", values=("Skipped", reason))
            detail.configure(text="Use Shift or Ctrl / Command to select multiple rows." if moves else "No moves remaining.")
            selected.configure(state="disabled")
            all_btn.configure(state="normal" if moves else "disabled")

        def change(_):
            ids = table.selection()
            selected.configure(state="normal" if any(i.isdigit() for i in ids) else "disabled")
            if ids:
                i = ids[0]
                if i.isdigit():
                    _, src, dst, _ = moves[int(i)]
                    detail.configure(text=f"From   {src.relative_to(self.root)}\nTo        {dst.relative_to(self.root)}")
                else:
                    detail.configure(text=skipped[int(i[1:])])

        def apply(every=False):
            ids = set(range(len(moves))) if every else {int(i) for i in table.selection() if i.isdigit()}
            batch = [m for i, m in enumerate(moves) if i in ids]
            if not batch or self.busy:
                return
            confirm = self.dialog("Confirm move", w)
            def cancel():
                confirm.destroy()
                w.grab_set()
            confirm.protocol("WM_DELETE_WINDOW", cancel)
            confirm.bind("<Escape>", lambda _: cancel())
            count = len(batch)
            ttk.Label(confirm, text=f"Move {count} {'item' if count == 1 else 'items'} now?").pack(anchor="w")
            ttk.Label(confirm, text="Existing files will never be replaced.").pack(pady=12)
            def start():
                cancel()
                w.withdraw()
                def done(errors):
                    moves[:] = [m for i, m in enumerate(moves) if i not in ids]
                    skipped.extend(errors)
                    refresh(f"Moved {len(batch)-len(errors)}    ·    ")
                    w.deiconify()
                    w.grab_set()
                    self.rescan()
                self.run("Moving…", lambda: core.relocate(self.root, self.records, self.opts, batch), done)
            ttk.Button(confirm, text="Cancel", command=cancel).pack(side="right")
            ttk.Button(confirm, text="Move", style="Active.TButton", command=start).pack(side="right", padx=8)

        table.bind("<<TreeviewSelect>>", change)
        ttk.Button(buttons, text="Close", command=w.destroy).pack(side="right")
        all_btn = ttk.Button(buttons, text="Move all…", command=lambda: apply(True))
        all_btn.pack(side="right", padx=8)
        selected = ttk.Button(buttons, text="Move selected…", command=apply, style="Active.TButton")
        selected.pack(side="right")
        refresh()
        return w, table

    def dialog(self, title, owner=None):
        w = tk.Toplevel(owner or self.win, padx=18, pady=16, background=self.bg)
        w.transient(owner or self.win)
        w.title(title)
        previous = self.win.grab_current()
        w.grab_set()
        if previous:
            def restore(event):
                if event.widget == w and previous.winfo_exists():
                    previous.grab_set()
            w.bind("<Destroy>", restore)
        w.bind("<Escape>", lambda _: w.destroy())
        return w

    def read(self, name, concert):
        self.read_by_row(self.records[name], concert)

    def read_by_row(self, row, concert, refresh=False):
        self.run("Opening article…", lambda: reader.fetch(STORE, row, concert, refresh),
                 lambda article: reader.show(self, article))

    def settings(self):
        if self.busy:
            messagebox.showinfo(APP, "Wait for the current operation to finish.")
            return
        w = self.dialog("Settings")
        opts = self.opts.copy()
        pref = ttk.Frame(w)
        pref.pack(fill="x", pady=(0, 14))
        ttk.Button(pref, text="About", command=self.about).pack(side="left")
        ttk.Label(pref, text="Check every").pack(side="left", padx=(15, 5))
        minutes = tk.StringVar(value=str(opts.get("minutes", 60)))
        ttk.Spinbox(pref, from_=5, to=1440, width=5, textvariable=minutes).pack(side="left")
        ttk.Label(pref, text="min").pack(side="left", padx=5)
        theme = ttk.Combobox(pref, width=9, state="readonly", values=["System", "Light", "Dark"])
        theme.set(opts["theme"])
        theme.pack(side="right")
        ttk.Label(pref, text="Theme").pack(side="right", padx=5)
        routes = dict(opts["routes"])
        folder = tk.StringVar(value=opts["root"])
        ttk.Label(w, text="Recording folder").pack(anchor="w")
        row = ttk.Frame(w)
        row.pack(fill="x", pady=(5, 10))
        ttk.Entry(row, textvariable=folder, width=52).pack(side="left")

        def choose():
            path = filedialog.askdirectory(parent=w, initialdir=folder.get())
            if path:
                folder.set(path)
        folder.trace_add("write", lambda *_: routes.clear())
        ttk.Button(row, text="Browse…", command=choose).pack(side="right", padx=(8, 0))
        flags = {}
        boxes = {}
        for key, text in [("tour", "Automatically move release to tour folder"), ("concert", "Use concert folders"),
                          ("extract", "Extract downloads"), ("delete", "Delete ZIP after extraction"),
                          ("updates", "Automatically check for updates")]:
            flags[key] = tk.BooleanVar(value=opts.get(key, False))
            boxes[key] = ttk.Checkbutton(w, text=text, variable=flags[key])
            boxes[key].pack(anchor="w", pady=3)

        pattern = tk.StringVar(value=opts.get("pattern", features.DEFAULT))
        ttk.Label(w, text="Concert folder pattern").pack(anchor="w", pady=(10, 3))
        field = ttk.Entry(w, textvariable=pattern)
        field.pack(fill="x")
        sample = ttk.Label(w)
        sample.pack(anchor="w", pady=(4, 0))
        def example(*_):
            try:
                sample.configure(text=features.folder(pattern.get(), "1988-06-18 Rose Bowl, Pasadena, CA, USA"))
            except ValueError as exc:
                sample.configure(text=str(exc))
        pattern.trace_add("write", example)
        example()
        def sync(*_):
            enabled = flags["extract"].get()
            boxes["delete"]["state"] = "normal" if enabled else "disabled"
            if not enabled:
                flags["delete"].set(False)
        flags["extract"].trace_add("write", sync)
        sync()
        ttk.Separator(w).pack(fill="x", pady=12)
        ttk.Label(w, text="Tour folders").pack(anchor="w")
        tour = ttk.Combobox(w, state="readonly", values=sorted(set(core.TOURS.values())))
        tour.current(0)
        tour.pack(fill="x", pady=6)
        label = ttk.Label(w)
        label.pack(anchor="w")

        def refresh(*_):
            label.configure(text=routes.get(tour.get(), "Unassigned"))
        tour.bind("<<ComboboxSelected>>", refresh)
        folder.trace_add("write", refresh)
        refresh()

        def assign():
            base = Path(folder.get()).expanduser().resolve()
            selected = filedialog.askdirectory(parent=w, initialdir=base)
            if selected:
                path = Path(selected).resolve()
                if path == base or not path.is_relative_to(base):
                    messagebox.showerror(APP, "Select a subfolder of the recording folder.", parent=w)
                    return
                routes[tour.get()] = str(path.relative_to(base))
                refresh()

        def detect():
            found = features.suggestions(Path(folder.get()).expanduser(), set(core.TOURS.values()) - routes.keys())
            if not found:
                messagebox.showinfo(APP, "No new matches found.", parent=w)
            elif messagebox.askyesno(APP, "Assign these folders?\n\n" + "\n".join(f"{k} → {v}" for k,v in found.items()), parent=w):
                routes.update(found)
                refresh()

        def save():
            if not minutes.get().isdigit() or not 5 <= int(minutes.get()) <= 1440:
                messagebox.showerror(APP, "Choose 5 to 1440 minutes.", parent=w)
                return
            try:
                features.folder(pattern.get(), "1988-06-18 Rose Bowl, Pasadena, CA, USA")
            except ValueError as exc:
                messagebox.showerror(APP, str(exc), parent=w)
                return
            base = Path(folder.get()).expanduser()
            if not base.is_absolute():
                messagebox.showerror(APP, "Enter an absolute path.", parent=w)
                return
            try:
                base.mkdir(parents=True, exist_ok=True)
            except OSError as e:
                messagebox.showerror(APP, str(e), parent=w)
                return
            if self.opts["queue"] and base.resolve() != self.root:
                messagebox.showerror(APP, "Finish or clear the download queue before changing folders.", parent=w)
                return
            self.opts.update(theme=theme.get(), minutes=int(minutes.get()), pattern=pattern.get())
            self.theme()
            for table in (self.table, self.jobs):
                table.tag_configure("odd", background=self.stripe)
            self.opts.update({k: var.get() for k, var in flags.items()}, root=str(base.resolve()), routes=routes)
            self.save()
            w.destroy()
            if self.records:
                self.rescan()
            else:
                self.check()
        actions = ttk.Frame(w)
        actions.pack(fill="x", pady=(14, 0))
        ttk.Button(actions, text="Choose folder…", command=assign).pack(side="left")
        ttk.Button(actions, text="Find folders", command=detect).pack(side="left", padx=4)
        ttk.Button(actions, text="Clear", command=lambda: (routes.pop(tour.get(), None), refresh())).pack(side="left", padx=6)
        ttk.Button(actions, text="Save", style="Active.TButton", command=save).pack(side="right")
        ttk.Button(actions, text="Cancel", command=w.destroy).pack(side="right", padx=6)

    def about(self):
        w = self.dialog("About", self.win.grab_current())
        ttk.Label(w, image=self.logo).pack()
        ttk.Label(w, text=f"{APP} {core.VERSION}   ·   Desktop edition").pack(anchor="w")
        ttk.Label(w, text="Find, download and organize recordings from DM Live.").pack(pady=10)
        ttk.Button(w, text="DM Live wiki", command=lambda: webbrowser.open(core.WIKI)).pack(fill="x")
        ttk.Button(w, text="GitHub project", command=lambda: webbrowser.open(core.REPO)).pack(fill="x")
        ttk.Button(w, text="Check for updates", command=lambda: (w.destroy(), self.update(True))).pack(fill="x")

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
                    messagebox.showinfo(APP, "You have the latest version.")
                return
            if not manual and version == self.opts.get("skip"):
                return
            w = self.dialog("Software update")
            ttk.Label(w, text=f"{APP} {version} is available on GitHub.").pack(pady=10)

            def skip():
                self.opts["skip"] = version
                self.save()
                w.destroy()
            for label, fn in [("Update", lambda: (webbrowser.open(core.REPO + "/releases/tag/v" + version), w.destroy())),
                              ("Skip this version", skip), ("Later", w.destroy)]:
                ttk.Button(w, text=label, command=fn).pack(side="left", padx=4)
        self.run("Checking for updates…", core.latest, done, not manual)


if __name__ == "__main__":
    root = tk.Tk()
    Checker(root, "--smoke" in sys.argv)
    root.mainloop()

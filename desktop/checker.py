"""dmlive Checker for macOS and Linux."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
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
        self.win.geometry("1040x630")
        self.win.minsize(800, 440)
        self.win.protocol("WM_DELETE_WINDOW", self.close)
        self.opts = {"root": str(HOME / "Downloads/DM Live"), "routes": {}, "updates": True}
        self.records, self.found = {}, {}
        if not smoke and STATE.exists():
            data = json.loads(STATE.read_text("utf8"))
            self.opts.update(data["settings"])
            self.records = data["records"]
        top = ttk.Frame(win, padding=12)
        top.pack(fill="x")
        self.mode = tk.StringVar(value="All packages")
        self.query = tk.StringVar()
        ttk.Combobox(top, state="readonly", width=14, textvariable=self.mode,
                     values=["All packages", "Missing", "ZIP", "Folder"]).pack(side="left")
        ttk.Entry(top, textvariable=self.query).pack(side="left", fill="x", expand=True, padx=8)
        for v in (self.mode, self.query):
            v.trace_add("write", self.render)
        for text, action in [("Check now", self.check), ("Rescan folder", self.rescan),
                             ("Settings", self.settings), ("About", self.about)]:
            ttk.Button(top, text=text, command=action).pack(side="left", padx=3)
        bottom = ttk.Frame(win, padding=12)
        bottom.pack(side="bottom", fill="x")
        for text, action in [("Download", self.download), ("Open page", self.open_page),
                             ("Show folder", self.open_folder), ("Review moves…", self.review)]:
            ttk.Button(bottom, text=text, command=action).pack(side="left", padx=(0, 6))
        self.status = tk.StringVar()
        ttk.Label(bottom, textvariable=self.status).pack(side="right")
        frame = ttk.Frame(win)
        frame.pack(fill="both", expand=True)
        self.table = ttk.Treeview(frame, columns=("Status", "Recording", "Tour", "ZIP package"), show="headings")
        for name, width in zip(self.table["columns"], [85, 390, 195, 335]):
            self.table.heading(name, text=name, anchor="w")
            self.table.column(name, width=width, minwidth=75)
        for orient, side, fill, fn, key in [("vertical", "right", "y", self.table.yview, "yscrollcommand"),
                                           ("horizontal", "bottom", "x", self.table.xview, "xscrollcommand")]:
            bar = ttk.Scrollbar(frame, orient=orient, command=fn)
            self.table[key] = bar.set
            bar.pack(side=side, fill=fill)
        self.table.pack(fill="both", expand=True)
        self.table.bind("<Double-1>", lambda _: self.open_page())
        self.render()
        if smoke:
            win.after(150, self.close)
        else:
            win.after(50, self.settings if not STATE.exists() else self.check)
            win.after(12000, self.auto_update)
            win.after(3600000, self.scheduled)

    @property
    def root(self):
        return Path(self.opts["root"]).resolve()

    def save(self):
        STORE.mkdir(parents=True, exist_ok=True)
        temp = STATE.with_suffix(".tmp")
        temp.write_text(json.dumps({"settings": self.opts, "records": self.records}), "utf8")
        temp.replace(STATE)

    def close(self):
        if self.busy:
            messagebox.showinfo(APP, "Wait for the current operation to finish.")
            return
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

    def render(self, *_):
        self.table.delete(*self.table.get_children())
        term, mode = self.query.get().casefold(), self.mode.get()
        for name, row in self.records.items():
            paths = self.found.get(name, [])
            types = {("ZIP" if p.name == name else "Folder") for p in paths} or {"Missing"}
            if mode != "All packages" and mode not in types:
                continue
            tour = core.event(name, row[0])[0]
            if term in f"{row[0]} {name} {tour}".casefold():
                self.table.insert("", "end", iid=name, values=(" + ".join(sorted(types)), row[0], tour, name))
        if not self.busy:
            self.status.set(f"{len(self.table.get_children())} shown   ·   {len(self.found)} on disk")

    def rescan(self):
        def done(found):
            self.found = found
            self.render()
        self.run("Scanning…", lambda: core.scan(self.root, self.records), done)

    def check(self):
        def done(result):
            self.records, self.found = result
            self.save()
            self.render()

        def fetch():
            records = core.catalogue()
            return records, core.scan(self.root, records)
        self.run("Checking DM Live…", fetch, done)

    def scheduled(self):
        if not self.busy and not self.win.grab_current():
            self.check()
        self.win.after(3600000, self.scheduled)

    def open_page(self):
        for name in self.table.selection()[:1]:
            page = self.records[name][2]
            if page.isdigit():
                webbrowser.open(core.WIKI + "/w/index.php?curid=" + page)

    def open_folder(self):
        path = self.root
        for name in self.table.selection()[:1]:
            if name in self.found:
                path = self.found[name][0]
                if path.name == name:
                    path = path.parent
        subprocess.Popen(["open" if sys.platform == "darwin" else "xdg-open", str(path)])

    def download(self):
        names = [name for name in self.table.selection() if name not in self.found]
        if not names:
            messagebox.showinfo(APP, "Select a missing recording first.")
            return
        def work():
            local = core.scan(self.root, self.records)
            for name in names:
                if name not in local:
                    core.download(self.root, name, self.records[name], self.opts)
        self.run(f"Downloading {len(names)} packages…", work, lambda _: self.rescan())

    def review(self):
        def done(result):
            moves, skipped = result
            w = self.dialog("Review moves")
            ttk.Label(w, text=f"{len(moves)} items to move   ·   {len(skipped)} conflicts skipped").pack(anchor="w")
            body = tk.Text(w, width=86, height=20, wrap="word")
            body.pack(fill="both", expand=True, pady=10)
            for _, src, dst, _ in moves:
                body.insert("end", f"{src}\n   →   {dst}\n\n")
            for name in skipped:
                body.insert("end", f"Skipped   {name}\n")
            body.configure(state="disabled")

            def finish(errors):
                if errors:
                    messagebox.showwarning(APP, "\n".join(errors[:10]))
                self.rescan()

            def apply():
                if messagebox.askyesno(APP, f"Move all {len(moves)} listed items now?", parent=w):
                    w.destroy()
                    self.run("Moving…", lambda: core.relocate(self.root, self.records, self.opts, moves), finish)
            ttk.Button(w, text="Close", command=w.destroy).pack(side="right")
            if moves:
                ttk.Button(w, text="Move all…", command=apply).pack(side="right", padx=8)
        if not (self.opts.get("tour") or self.opts.get("concert")):
            messagebox.showinfo(APP, "Enable tour or concert folders in Settings first.")
            return
        self.run("Scanning…", lambda: core.preview(self.root, self.records, self.opts), done)

    def dialog(self, title):
        w = tk.Toplevel(self.win, padx=18, pady=16)
        w.transient(self.win)
        w.title(title)
        w.grab_set()
        w.bind("<Escape>", lambda _: w.destroy())
        return w

    def settings(self):
        if self.busy:
            messagebox.showinfo(APP, "Wait for the current operation to finish.")
            return
        w = self.dialog("Settings")
        opts = self.opts.copy()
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

        def save():
            base = Path(folder.get()).expanduser()
            if not base.is_absolute():
                messagebox.showerror(APP, "Enter an absolute path.", parent=w)
                return
            try:
                base.mkdir(parents=True, exist_ok=True)
            except OSError as e:
                messagebox.showerror(APP, str(e), parent=w)
                return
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
        ttk.Button(actions, text="Clear", command=lambda: (routes.pop(tour.get(), None), refresh())).pack(side="left", padx=6)
        ttk.Button(actions, text="Save", command=save).pack(side="right")
        ttk.Button(actions, text="Cancel", command=w.destroy).pack(side="right", padx=6)

    def about(self):
        w = self.dialog("About")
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

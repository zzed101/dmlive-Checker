"""Download controls. Only the Tk thread mutates the queue."""
from concurrent.futures import ThreadPoolExecutor
from threading import Event
import time
import tkinter as tk
from tkinter import ttk
import features
import library_core as core
from widgets import Grid, label, check, button, spinner, place, popup


class Transfer:
    def __init__(self):
        self.pause, self.stop = Event(), Event()
        self.start = time.monotonic()
        self.stats = (0, 0)
        self.future = None
        self.policy = (False, False)

    def progress(self, n, total):
        self.stats = (n, total)
        while self.pause.is_set() and not self.stop.wait(.1):
            pass
        if self.stop.is_set():
            raise InterruptedError("Stopped")

    def work(self, root, name, row, opts):
        if opts.get("saved_zip"):
            from pathlib import Path
            path = Path(opts["saved_zip"])
            if (not path.is_relative_to(root) or path.resolve() != path or path.name != name
                    or not path.is_file() or path.stat().st_size != opts["saved_size"]):
                raise ValueError("The saved ZIP is missing or has changed.")
            core.extract(path, False)
        elif not core.scan(root, {name:row}):
            core.download(root, name, row, opts, self.progress, lambda: self.policy)
        return core.scan(root, {name:row}).get(name, [])


class Queue:
    def __init__(self, app, page):
        self.app, self.page = app, page
        self.names = app.opts["queue"]
        self.paused = set(self.names)
        self.running, self.finished, self.errors = {}, {}, {}
        self.pool = ThreadPoolExecutor(max_workers=5)
        self.exiting = False
        self.timer = None
        self.files = tk.IntVar(value=app.opts.get("parallel", 1))
        self.lanes = tk.IntVar(value=app.opts.get("connections", 2))
        self.auto = tk.BooleanVar(value=app.opts.get("extract", False))
        label(page, "Parallel files", 12, 11, 82, "muted")
        spinner(page, self.files, 98, 12, 50, 1, 5, self.configure)
        label(page, "Connections per file", 169, 11, 134, "muted")
        spinner(page, self.lanes, 305, 12, 50, 1, 5, self.configure)
        check(page, "Auto-extract ZIPs", self.auto, 379, 11, 165, self.configure)
        button(page, "Pause all", lambda: self.pause(self.names), -224, 9, 100)
        button(page, "Resume all", lambda: self.resume(self.names), -114, 9, 100)
        self.hint = label(page, "", 12, 39, -26, "muted", 22)
        self.update_hint()
        widths = {"ZIP package":185, "Status":108, "Progress":76, "Received / total":161, "Speed":96, "ETA":75}
        self.table = place(Grid(page, widths, saved=app.opts.setdefault("jobs_layout", {}),
                                weights={"ZIP package":5, "Received / total":1}), 0, 66, 0, -155)
        self.table.changed = self.selected
        self.table.context = self.menu
        self.table.enter = self.open
        self.table.canvas.bind("<Delete>", lambda _: self.remove())
        self.bar = place(ttk.Progressbar(page, maximum=100), 0, -89, 0, 6)
        self.note = label(page, "", 12, -80, -26, "muted", 27)
        self.actions = [button(page, title, action, 14+122*i, -41, 112) for i,(title,action) in enumerate([
            ("Pause", lambda: self.pause(self.table.selection())), ("Resume", lambda: self.resume(self.table.selection())),
            ("Remove", self.remove), ("Show folder", self.open)])]
        button(page,"Find and extract ZIPs…",self.find_zips,502,-41,174)
        self.clear = button(page, "Clear finished", self.clear_finished, -148, -41, 134)

    def update_hint(self):
        count = self.app.opts.get("parallel",1)*self.app.opts.get("connections",2)
        advice = ("High concurrency. Reduce to 1 file × 2 connections if transfers stall." if count>4
                  else "Start with 1 file × 2 connections. Try 2 × 2 if stable.")
        self.hint.configure(text=f"Up to {count} simultaneous connections    ·    {advice}")

    def find_zips(self):
        from preferences import zip_review
        root, busy = self.app.root, set(self.names)
        self.app.run("Looking for ZIPs…", lambda:core.find_zips(root,busy),
                     lambda result:zip_review(self.app,root,result))

    def configure(self):
        try:
            self.app.opts.update(parallel=max(1,min(5,self.files.get())), connections=max(1,min(5,self.lanes.get())),
                                 extract=self.auto.get())
        except tk.TclError:
            return
        self.update_hint()
        if not self.auto.get():
            self.app.opts["delete"] = False
        self.sync_extraction()
        self.app.save()
        self.pump()

    def sync_extraction(self):
        for name in self.names:
            opts = self.app.opts["job_options"].setdefault(name, self.options())
            if opts.get("override") or opts.get("saved_zip"):
                continue
            opts["extract"] = self.auto.get()
            opts["delete"] = bool(opts["extract"] and opts.get("delete") and self.app.opts.get("delete"))
            if name in self.running:
                self.running[name].policy = (opts["extract"], opts["delete"])

    def options(self):
        return {k:self.app.opts.get(k) for k in ("tour","routes","concert","pattern","extract","delete")}

    def enqueue(self, names):
        app = self.app
        for n in names:
            if n not in self.names and n not in app.found:
                self.finished.pop(n, None)
                self.names.append(n)
                app.opts["job_options"][n] = self.options()
        app.save()
        app.show(1)
        app.render()
        self.pump()

    def pump(self):
        if self.exiting:
            return
        self.sync_extraction()
        for name in self.names:
            if len(self.running) >= self.app.opts.get("parallel", 1):
                break
            if name in self.running or name in self.paused:
                continue
            t = Transfer()
            self.running[name] = t
            opts = dict(self.app.opts["job_options"].get(name, self.app.opts),
                        connections=self.app.opts.get("connections", 2))
            t.policy = (opts.get("extract"), opts.get("delete"))
            t.future = self.pool.submit(t.work, self.app.root, name, self.app.records[name], opts)
        self.render()
        if self.running and self.timer is None:
            self.timer = self.page.after(200, self.poll)

    def poll(self):
        self.timer = None
        for n, t in list(self.running.items()):
            if not t.future.done():
                continue
            del self.running[n]
            try:
                paths = t.future.result()
                if paths:
                    self.app.found[n] = paths
                self.finished[n] = self.row(n, "Finished", t)
                if t.stats[1]:
                    self.app.opts.setdefault("zip_bytes", {})[n] = t.stats[1]
                self.drop(n)
            except Exception as exc:
                if t.stop.is_set():
                    if not self.exiting:
                        self.drop(n)
                else:
                    self.paused.add(n)
                    self.errors[n] = str(exc)
            self.app.save()
            self.app.render()
        if self.exiting:
            if self.running:
                self.timer = self.page.after(200, self.poll)
            else:
                self.app.close()
        else:
            self.pump()

    @staticmethod
    def row(name, state, task=None):
        n, total = task.stats if task else (0, 0)
        rate = n / max(.1,time.monotonic()-task.start) if task and state == "Downloading" else 0
        return {"ZIP package":name, "Status":state,
                "Progress":f"{n/total:.0%}" if total else "100%" if state=="Finished" else "",
                "Received / total":f"{features.size(n)} / {features.size(total)}" if total else features.size(n) if n else "",
                "Speed":(features.size(int(rate))+"/s") if rate else "",
                "ETA":f"{round((total-n)/rate)} s" if rate and total else ""}

    def render(self):
        rows = {}
        for n in self.names:
            task = self.running.get(n)
            local = self.app.opts["job_options"].get(n, {}).get("saved_zip")
            state = "Failed" if n in self.errors else "Paused" if n in self.paused else "Downloading" if task else "Queued"
            rows[n] = self.row(n, "Extracting" if local and state == "Downloading" else state, task)
        rows.update(self.finished)
        self.app.tabs[1].change(caption=f"Downloads  {len(self.names)}")
        self.table.set_rows(rows, "Select a recording and choose Download, or use Add link.")
        self.bar["value"] = 100*sum(t.stats[0] for t in self.running.values())/max(1,sum(t.stats[1] for t in self.running.values()))

    def selected(self):
        sel = self.table.selection()
        for b, enabled in zip(self.actions, (any(n in self.names and n not in self.paused for n in sel),
                                             any(n in self.paused for n in sel), bool(sel), len(sel)==1)):
            b.change(enabled=enabled)
        self.clear.change(enabled=bool(self.finished))
        self.note.configure(text=next((self.errors[n] for n in sel if n in self.errors),
                                     "Connection limits apply when a download starts."))

    def pause(self, names):
        for n in names:
            if n in self.names:
                self.paused.add(n)
                if n in self.running:
                    self.running[n].pause.set()
        self.render()

    def resume(self, names):
        for n in names:
            self.paused.discard(n)
            self.errors.pop(n, None)
            if n in self.running:
                self.running[n].pause.clear()
        self.pump()

    def drop(self, n):
        if n in self.names:
            self.names.remove(n)
        self.app.opts["job_options"].pop(n, None)
        self.errors.pop(n, None)
        self.paused.discard(n)

    def remove(self):
        for n in self.table.selection():
            if n in self.running:
                self.running[n].stop.set()
            else:
                self.finished.pop(n, None)
                self.drop(n)
        self.app.save()
        self.app.render()

    def open(self):
        for n in self.table.selection()[:1]:
            paths = self.app.found.get(n)
            if paths:
                self.app.open_path(paths[0].parent)
            else:
                opts = self.app.opts["job_options"].get(n, self.app.opts)
                try:
                    path = core.destination(self.app.root, n, self.app.records[n][0], opts)
                    self.app.open_path(path if path.is_dir() else self.app.root)
                except ValueError as exc:
                    self.app.info(str(exc))

    def menu(self, e):
        entries = [(b.caption, b.invoke if b.enabled else None) for b in self.actions]
        names = self.table.selection()
        editable = [n for n in names if n in self.names and n not in self.running
                    and not self.app.opts["job_options"].get(n, {}).get("saved_zip")]
        def mode(value):
            for name in editable:
                if name in self.names and name not in self.running:
                    opts = self.app.opts["job_options"].setdefault(name, self.options())
                    opts["override"] = value is not None
                    opts["extract"] = value
                    if value is False:
                        opts["delete"] = False
            self.sync_extraction()
            self.app.save()
        if editable:
            entries.extend([("", None), ("Extract after download", lambda: mode(True)),
                            ("Keep ZIP only", lambda: mode(False)), ("Use auto-extract setting", lambda: mode(None))])
        saved = [n for n in names if n in self.finished and n in self.app.records
                 and any(p.name == n for p in self.app.found.get(n, []))]
        if saved:
            entries.extend([("",None), ("Extract saved ZIPs and keep originals", lambda: self.extract_saved(saved))])
        popup(self.page, entries, e.x_root, e.y_root)

    def extract_saved(self, names):
        for name in names:
            paths = [p for p in self.app.found.get(name, []) if p.name == name and not p.with_suffix("").exists()]
            if len(paths) != 1 or name in self.names:
                continue
            try:
                size = paths[0].stat().st_size
            except OSError as exc:
                self.app.info(str(exc))
                continue
            self.app.opts["job_options"][name] = dict(saved_zip=str(paths[0]), saved_size=size)
            self.finished.pop(name, None)
            self.names.append(name)
        self.app.save()
        self.pump()

    def clear_finished(self):
        self.finished.clear()
        self.render()

    def confirm_exit(self):
        w = self.app.dialog("Downloads", width=460, height=152)
        label(w, "Stop downloads and exit?", 20, 12, 420, "bold")
        label(w, "Unfinished files restart when you resume the queue.", 20, 46, 420)
        def stop():
            w.destroy()
            self.exiting = True
            for t in self.running.values():
                t.stop.set()
            if not self.running:
                self.app.close()
        button(w, "Exit", stop, 192, 104, 120, "primary")
        button(w, "Cancel", w.destroy, 320, 104, 120).focus_set()

    def shutdown(self):
        self.pool.shutdown(wait=False, cancel_futures=True)


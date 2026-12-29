"""Exercise the desktop UI in an isolated profile on a hosted runner."""
import sys
import tempfile
import time
import tkinter as tk
from pathlib import Path
import subprocess
import ctypes
import checker
from widgets import Button

out = Path("screenshots").resolve()
out.mkdir(exist_ok=True)
if sys.platform == "darwin":
    subprocess.run(["clang", "-framework", "Cocoa", "-dynamiclib", "scripts/window.m", "-o", "window.dylib"], check=True)
    capture = ctypes.CDLL("./window.dylib").capture
    capture.argtypes = [ctypes.c_char_p, ctypes.c_char_p]


def snap(window, name):
    window.update()
    window.after(300)
    window.update()
    path = out / (name + ".png")
    if sys.platform == "darwin":
        assert capture(window.title().encode(), bytes(path))
    elif sys.platform == "win32":
        from PIL import ImageGrab
        ImageGrab.grab(window=window.winfo_id()).save(path)
    else:
        subprocess.run(["import", "-window", str(window.winfo_id()), str(path)], check=True)
    assert path.stat().st_size > 4000, path


def button(window, title):
    def children(parent):
        for child in parent.winfo_children():
            yield child
            yield from children(child)
    return next(b for b in children(window) if isinstance(b, Button) and b.caption == title)


def wait():
    timeout = time.monotonic() + 10
    while app.busy:
        win.update()
        assert time.monotonic() < timeout


with checker.core.staging(tempfile.gettempdir()) as tmp:
    win = tk.Tk()
    errors = []
    win.report_callback_exception = lambda *exc: errors.append(exc)
    app = checker.Checker(win, None)
    root = Path(tmp).resolve()
    app.store = root / ".storage"
    app.opts.update(root=str(root), concert=True, theme="Dark")
    app.theme()
    for date, venue in [
        ("2024-04-08", "Lanxess-Arena, Cologne, Germany"),
        ("2024-04-05", "Lanxess-Arena, Cologne, Germany"),
        ("2024-04-03", "Lanxess-Arena, Cologne, Germany"),
        ("2024-03-26", "MVM Dome, Budapest, Hungary"),
        ("2024-03-05", "Accor Arena, Paris, France"),
        ("2024-02-24", "O2 Arena, Prague, Czech Republic"),
        ("2024-02-17", "Barclays Arena, Hamburg, Germany"),
        ("2024-02-13", "Mercedes-Benz Arena, Berlin, Germany"),
        ("2024-02-08", "Ziggo Dome, Amsterdam, The Netherlands"),
        ("2024-02-06", "Sportpaleis, Antwerp, Belgium")]:
        for source, suffix in enumerate(["aud.DPA4061.0.flac1644", "matrix.0.flac2496"], 1):
            name = f"dm{date}.{suffix}.zip"
            app.records[name] = [f"{date} {venue}/Source {source}", "", "1"]
            if len(app.records) % 3 == 0:
                (root / name).write_bytes(b"fixture")
            elif len(app.records) % 3 == 1:
                (root / name[:-4]).mkdir()
    app.opts["unread"] = list(app.records)[:2]
    app.queue.names.extend([n for i,n in enumerate(app.records) if i % 3 == 1][:2])
    app.queue.paused.update(app.queue.names)
    app.found = checker.core.scan(root, app.records)
    app.render()
    app.mode.set("ZIP")
    assert len(app.table.get_children()) == 6
    app.mode.set("All packages")
    app.query.set("Paris")
    assert len(app.table.get_children()) == 2
    app.query.set("")
    snap(win, "recordings")
    app.show(1)
    snap(win, "downloads")
    app.show(0)
    app.filter_dialog()
    snap(win, "filters")
    app.filter_dialog()
    app.settings()
    settings = win.grab_current()
    snap(settings, "settings")
    for caption, name in [("About","about"),("Storage","storage")]:
        button(settings, caption).invoke()
        snap(settings, name)
        button(next(p for p in settings.winfo_children() if p.winfo_children() and any(
            isinstance(child,Button) and child.caption=="Back" for child in p.winfo_children())), "Back").invoke()
    for caption, name in [("Manage tour folders…","tours"),("Folder naming…","naming")]:
        button(settings,caption).invoke()
        win.update()
        sub=win.grab_current()
        snap(sub,name)
        button(sub,"Cancel").invoke()
        win.update()
        assert win.grab_current()==settings
    button(settings,"Cancel").invoke()
    win.update()
    app.add_link()
    snap(win.grab_current(),"add")
    win.grab_current().destroy()
    app.order("Recording")
    assert app.table.get_children()[0].startswith("dm2024-02-06")
    app.order("Recording")
    app.filters = {"Recording type": "Matrix"}
    app.render()
    assert len(app.table.get_children()) == 10
    app.filters.clear()
    app.render()
    row = app.records[next(iter(app.records))]
    body = "## Recording details\n\nSample article for the offline viewer test."
    logo = (checker.core.BASE.parent / "assets/mark.png").read_bytes()
    checker.reader.show(app, (row, False, body, [("https://dmlive.wiki/test.png", logo)]))
    win.update()
    article = win.grab_current()
    body_widget = next(x for x in article.winfo_children() if isinstance(x, tk.Text))
    assert body_widget.window_names(), "Missing inline image"
    article.destroy()
    plan = checker.core.preview(root, app.records, app.opts)
    w, table = app.preview(plan)
    table.selection_set(("0", "2"))
    snap(w, "review")
    button(w, "Move selected…").invoke()
    win.update()
    button(win.grab_current(), "Cancel").invoke()
    assert all(src.exists() for _, src, _, _ in plan[0])
    before = list(plan[0])
    button(w, "Move selected…").invoke()
    win.update()
    button(win.grab_current(), "Move").invoke()
    wait()
    for i, (_, src, dest, _) in enumerate(before):
        assert dest.exists() == (i in (0, 2)) and src.exists() != dest.exists()
    assert len(table.get_children()) == len(before) - 2
    w.destroy()
    app.opts["theme"] = "Light"
    app.theme()
    app.render()
    snap(win, "light")
    app.table.selection_set(next(iter(app.records)))
    assert not errors, errors
    app.close()


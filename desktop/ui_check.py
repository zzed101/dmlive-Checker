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
    while app.busy or app.reading:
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
    # Public package fields from the indexed DM Live pages. Only local states are staged.
    lines = Path(__file__).with_name("sample.tsv").read_text("utf8").splitlines()
    for i, line in enumerate(lines):
        name, title, page = line.split("\t")
        app.records[name] = [title, "", page]
        if i in (0, 5, 6, 12, 14, 17, 20):
            (root / name).write_bytes(b"fixture")
        if i in (2, 4, 6, 7, 9, 10, 14, 16, 19, 21):
            (root / name[:-4]).mkdir()
        if i in (3, 11):
            app.queue.names.append(name)
    app.opts["unread"] = list(app.records)[:2]
    app.queue.paused.update(app.queue.names)
    app.found = checker.core.scan(root, app.records)
    app.render()
    app.mode.set("ZIP")
    assert len(app.table.get_children()) == 7
    app.mode.set("All packages")
    app.query.set("Paris")
    assert len(app.table.get_children()) == 2
    app.query.set("")
    app.table.selection_set(list(app.records)[5])
    app.selected()
    win.geometry("1280x690")
    snap(win, "recordings")
    app.show(1)
    snap(win, "downloads")
    app.show(0)
    app.filter_dialog()
    app.opts["theme"] = "Light"
    app.theme()
    app.facets["Quality"].var.set("24 bit / 96 kHz")
    app.apply_filters()
    win.geometry("1280x510")
    snap(win, "filters")
    app.clear.invoke()
    app.opts["theme"] = "Dark"
    app.theme()
    win.geometry("1160x660")
    win.update()
    facet = app.facets["Recording type"]
    facet.invoke()
    win.update()
    popup = win.grab_current()
    menu = next(c for c in popup.winfo_children() if isinstance(c, tk.Listbox))
    menu.activate(facet.values.index("Matrix"))
    menu.event_generate("<Return>")
    win.update()
    assert len(app.table.keys) == 1 and not win.grab_current(), (app.filters,errors)
    app.clear.invoke()
    app.filter_dialog()
    win.update()
    grid = app.table
    from types import SimpleNamespace
    grid.press(SimpleNamespace(x=grid.spans[-1][2]-1,y=5))
    grid.motion(SimpleNamespace(x=grid.spans[-1][2]-41,y=5))
    grid.release(SimpleNamespace(x=grid.spans[-1][2]-41,y=5))
    assert grid.manual["ZIP package"] == grid.spans[-1][2]-grid.spans[-1][1]-40
    grid.toggle("ZIP package")
    assert "ZIP package" not in grid.columns
    grid.toggle(None)
    win.update()
    app.settings()
    settings = win.grab_current()
    snap(settings, "settings")
    delete = button(settings, "Delete ZIP after extraction")
    assert not delete.enabled
    button(settings, "Extract downloads").invoke()
    assert delete.enabled
    delete.invoke()
    button(settings, "Extract downloads").invoke()
    assert not delete.enabled and not delete.var.get()
    for caption, name in [("About","about"),("Storage","storage")]:
        button(settings, caption).invoke()
        snap(settings, name)
        back = button(settings.winfo_children()[-1], "Back")
        back.invoke()
        win.update()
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
    assert app.table.get_children()[0].startswith("dm2024-03-05")
    app.order("Recording")
    app.filters = {"Recording type": "Matrix"}
    app.render()
    assert len(app.table.get_children()) == 1
    app.filters.clear()
    app.render()
    row = app.records[next(iter(app.records))]
    body = ("## Recording details\n\nAudience recording · Source 1\n\n"
            "## Lineage\n\nDPA 4061 microphones → digital recorder → FLAC (16 bit, 44.1 kHz)\n\n"
            "## Notes\n\nSample article and image used to test the offline Reader.")
    logo = (checker.core.BASE.parent / "assets/mark.png").read_bytes()
    checker.reader.show(app, (row, False, body, [("https://dmlive.wiki/test.png", logo)]))
    win.update()
    article = win.grab_current()
    body_widget = next(x for x in article.winfo_children() if isinstance(x, tk.Text))
    gallery = next(x for x in article.winfo_children() if isinstance(x, checker.reader.Gallery))
    assert gallery.find_withtag("photo"), errors
    snap(article, "reader")
    gallery.event_generate("<ButtonPress-1>", x=60, y=40)
    gallery.event_generate("<ButtonRelease-1>", x=60, y=40)
    win.update()
    assert not body_widget.winfo_ismapped()
    initial = gallery.view.width()
    gallery.event_generate("<MouseWheel>", delta=120, x=300, y=220)
    assert gallery.view.width()>initial
    x = gallery.x
    gallery.event_generate("<ButtonPress-1>", x=60, y=40)
    gallery.event_generate("<B1-Motion>", x=100, y=40)
    gallery.event_generate("<ButtonRelease-1>", x=100, y=40)
    assert gallery.x == x+40 and not body_widget.winfo_ismapped()
    from unittest.mock import patch
    with patch.object(checker.reader, "fetch", return_value=(row, True, "Concert notes", [])):
        button(article, "Concert").invoke()
        wait()
        win.update()
        assert "Concert notes" in body_widget.get("1.0", "end") and not gallery.winfo_ismapped()
        button(article, "Recording").invoke()
        win.update()
        assert gallery.winfo_ismapped()
    article.destroy()
    plan = checker.core.preview(root, app.records, app.opts)
    w, table = app.preview(plan)
    table.selection_set(("0", "2"))
    snap(w, "review")
    button(w, "Move selected…").invoke()
    win.update()
    snap(win.grab_current(),"confirm")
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
    snap(w,"remaining")
    w.destroy()
    checker.preferences.report(app)
    snap(win.grab_current(),"status")
    win.grab_current().destroy()
    from zipfile import ZipFile
    fake = root / "Saved"
    fake.mkdir()
    with ZipFile(fake/"fixture.zip","w") as z:
        z.writestr("fixture/file.txt",b"fixture")
    app.opts.update(extract=True,delete=True)
    app.show(0)
    app.mode.set("Missing")
    button(win, "Find and extract ZIPs…").invoke()
    wait()
    assert app.root == root
    review = app.bulk
    assert not win.grab_current() and not review.transient()
    table = next(c for c in review.winfo_children() if isinstance(c, checker.Grid))
    win.update()
    table.selection_set(next(k for k in table.keys if table.rows[k]["Recording"]=="fixture.zip"))
    button(review,"Extract selected…").invoke()
    win.update()
    button(win.grab_current(),"Extract").invoke()
    assert app.extracting and not app.busy and not win.grab_current()
    app.show(1)
    assert app.current == 1
    app.show(0)
    timeout = time.monotonic() + 10
    while app.extracting:
        win.update()
        assert time.monotonic() < timeout
    wait()
    assert not (fake/"fixture.zip").exists() and (fake/"fixture/file.txt").read_bytes()==b"fixture"
    review.destroy()
    app.mode.set("All packages")
    app.opts["theme"] = "Light"
    app.theme()
    app.render()
    snap(win, "light")
    app.table.selection_set(next(iter(app.records)))
    assert not errors, errors
    app.close()


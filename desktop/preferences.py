"""Settings pages, organization tools and collection status."""
from pathlib import Path
import json
import platform
import os
import sys
import plistlib
import sqlite3
import tkinter as tk
from tkinter import ttk, filedialog
import webbrowser
import features
import library_core as core
from widgets import button, check, entry, label, place, rule, spinner, Combo, Grid, MAC, switch_page

EXAMPLES = ["1988-06-18 Rose Bowl, Pasadena, CA, USA",
            "2024-04-08 Lanxess-Arena, Cologne, Germany",
            "1980-10-30 Bridge House, London, England, UK"]


def login_file():
    if MAC:
        return Path.home() / "Library/LaunchAgents/com.github.zzed101.dmliveChecker.plist"
    config = os.getenv("XDG_CONFIG_HOME") or Path.home()/".config"
    return Path(config) / "autostart/dmlive-checker.desktop"


def login_config():
    command = [sys.executable]
    if not getattr(sys, "frozen", False):
        command.append(str(Path(__file__).resolve().with_name("checker.py")))
    command.append("--minimized")
    if MAC:
        return plistlib.dumps(dict(Label="com.github.zzed101.dmliveChecker",
                                  ProgramArguments=command, RunAtLoad=True))
    def quoted(arg):
        if any(c in arg for c in '\n\r'):
            raise ValueError("Invalid application path")
        arg = arg.replace("%","%%")
        for char in ('\\','"', '`', '$'):
            arg = arg.replace(char, '\\'+char)
        return '"'+arg.replace('\\','\\\\')+'"'
    line = " ".join(map(quoted,command))
    return ("[Desktop Entry]\nType=Application\nName=dmlive Checker\n"
            "Icon=dmlive-checker\nTerminal=false\nExec="+line+"\n").encode()


def set_login(path, enabled):
    if enabled:
        data = login_config()
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("xb") as file:
            file.write(data)
    elif not path.is_symlink() and path.read_bytes() == login_config():
        path.unlink()
    else:
        raise ValueError("This login entry was modified outside dmlive Checker. Manage it in system settings.")


def settings(app):
    if app.busy:
        app.info("Wait for the current operation to finish.")
        return
    w = app.dialog("Settings")
    login = login_file()
    initial_login = login.is_file()
    startup = tk.BooleanVar(value=initial_login)
    page, about, storage = [place(ttk.Frame(w), 0, 0, 0, 0) for _ in range(3)]
    opts = app.opts
    routes = dict(opts["routes"])
    folder = tk.StringVar(value=opts["root"])
    mode = tk.StringVar(value=opts["theme"])
    minutes = tk.StringVar(value=opts.get("minutes", 60))
    pattern = tk.StringVar(value=opts.get("pattern", features.DEFAULT))
    flags = {k:tk.BooleanVar(value=opts.get(k, k in ("notify_new", "notify_missing")))
             for k in ("tour", "concert", "notify_new", "notify_missing", "extract", "delete", "updates")}

    def choose():
        value = filedialog.askdirectory(parent=w, initialdir=folder.get())
        if value and value != folder.get():
            folder.set(value)

    def options():
        base = Path(folder.get()).expanduser()
        if not base.is_absolute():
            raise ValueError("Enter an absolute path.")
        base = base.resolve()
        if base != app.root and (app.queue.names or app.queue.running):
            raise ValueError("Finish or clear the download queue before changing folders.")
        if not minutes.get().isdigit() or not 5 <= int(minutes.get()) <= 1440:
            raise ValueError("Choose 5 to 1440 minutes.")
        return dict(opts, **{k:v.get() for k,v in flags.items()}, root=str(base), routes=routes.copy(),
                    pattern=pattern.get(), theme=mode.get(), minutes=int(minutes.get()))

    def save():
        try:
            values = options()
            if values["tour"] and not routes:
                raise ValueError("Assign a tour folder first, or turn off automatic moves.")
            Path(values["root"]).mkdir(parents=True, exist_ok=True)
            if initial_login != startup.get():
                set_login(login, startup.get())
        except (ValueError, OSError) as exc:
            app.info(str(exc))
            return
        app.opts.update(values)
        app.queue.auto.set(values["extract"])
        app.queue.sync_extraction()
        app.schedule()
        app.save()
        w.destroy()
        if not app.busy:
            app.rescan() if app.records else app.check()

    def preview():
        try:
            values = options()
        except ValueError as exc:
            app.info(str(exc))
            return
        if Path(values["root"]) != app.root:
            app.info("Save the new recording folder and let the scan finish first.")
        elif app.queue.running:
            app.info("Wait for active downloads to finish before moving recordings.")
        elif not (values["tour"] or values["concert"]):
            app.info("Enable tour or concert folders to preview a move.")
        else:
            def done(result):
                if w.winfo_exists():
                    review(app, result, values)
            app.run("Scanning…", lambda: core.preview(app.root, app.records, values), done)

    def cancel():
        app.theme()
        w.destroy()

    def sync():
        delete.change(enabled=flags["extract"].get())
        if not flags["extract"].get():
            flags["delete"].set(False)

    def manage():
        root = Path(folder.get()).expanduser()
        if not root.is_dir():
            app.info("Choose an existing recording folder first.")
            return
        manager(app, root.resolve(), routes)

    def folder_changed(*_):
        routes.clear()
        flags["tour"].set(False)

    folder.trace_add("write", folder_changed)
    w.protocol("WM_DELETE_WINDOW", cancel)
    w.bind("<Escape>", lambda _: cancel())
    label(page, "Recording folder", 18, 12, 400, "bold")
    entry(page, folder, 20, 40, 348, 28)
    button(page, "Browse…", choose, 376, 40, 100)
    label(page, "Keep the ZIP name for extracted folders. Subfolders are included.", 18, 68, 458, "muted")
    check(page, "Automatically move release to tour folder", flags["tour"], 20, 101, 284, lambda: manage() if flags["tour"].get() and not routes else None)
    button(page, "Manage tour folders…", manage, 308, 99, 168)
    check(page, "Use concert folders", flags["concert"], 20, 137, 280)
    button(page, "Folder naming…", lambda: naming(app,pattern), 308, 135, 168)
    label(page, "Organize existing recordings", 18, 174, 280, "muted")
    button(page, "Review moves…", preview, 308, 171, 168)
    rule(page, 214)
    label(page, "Automatic checks", 18, 224, 240, "bold")
    label(page, "Check every", 18, 254, 88, "muted")
    spinner(page, minutes, 108, 254, 70, 5, 1440)
    label(page, "minutes", 184, 254, 114, "muted")
    check(page, "Start minimized when I sign in", startup, 20, 283, 450)
    check(page, "Notify me about new releases", flags["notify_new"], 20, 309, 450)
    check(page, "Notify me when a recording is missing", flags["notify_missing"], 20, 335, 450)
    rule(page, 370)
    label(page, "Downloads", 18, 378, 240, "bold")
    check(page, "Extract downloads", flags["extract"], 20, 403, 180, sync)
    delete = check(page, "Delete ZIP after extraction", flags["delete"], 212, 403, 254)
    sync()
    label(page, "ZIPs are deleted only after all extracted files pass verification.", 18, 429, 456, "muted")
    rule(page, 460)
    label(page, "Theme", 18, 471, 105, "bold")
    Combo(page, mode, ["System","Light","Dark"], lambda: app.theme(mode.get()), 133, 471, 165)
    def show(target):
        switch_page((page, about, storage), target)
        if target != page:
            next(b for b in target.winfo_children() if getattr(b, "caption", "") == "Back").focus_set()
        else:
            page.focus_set()
        if target == storage:
            refresh()
    for i,(title,fn) in enumerate([("About",lambda:show(about)),("Storage",lambda:show(storage)),
                                   ("Save",save),("Cancel",cancel)]):
        button(page, title, fn, 20+116*i, -40, 108, "primary" if i == 2 else "normal")
    place(ttk.Label(about, image=app.logo, anchor="center", padding=0, borderwidth=0), 20, 22, 46, 46)
    label(about,"dmlive Checker",78,21,380,"bold")
    label(about,f"Version {core.VERSION}   ·   {('macOS' if MAC else 'Linux')} {platform.machine()}",78,44,380,"muted")
    rule(about,89)
    label(about,"Your DM Live collection",20,106,456,"bold")
    for i,line in enumerate(["Compare your recordings with the wiki, download missing",
                             "sources and organize them by tour and concert. The Reader",
                             "saves articles and images after each wiki check."]):
        label(about,line,20,137+i*22,456,"muted")
    label(about,"Independent project. Page text and images by DM Live contributors.",20,217,456,"muted")
    button(about,"DM Live wiki",lambda:webbrowser.open(core.WIKI),20,254,224)
    button(about,"GitHub project",lambda:webbrowser.open(core.REPO),252,254,224)
    rule(about,311)
    label(about,"Software updates",20,330,456,"bold")
    check(about,"Automatically check for updates",flags["updates"],20,364,456)
    label(about,"Checks GitHub on startup and daily. You decide when to install.",20,390,456,"muted")
    button(about,"Check for updates",lambda:app.update(True),20,431,224)
    refresh = storage_page(app, storage)
    for sub in (about, storage):
        button(sub, "Back", lambda:show(page), 20, -40, 108)
    show(page)
    return w


def naming(app, pattern):
    w = app.dialog("Folder naming", width=604, height=368)
    var = tk.StringVar(value=pattern.get())
    label(w,"Folder name pattern",20,12,564,"bold")
    field = entry(w,var,20,39,564)
    label(w,"Insert a field at the cursor. The second row converts its value to uppercase.",20,73,564,"muted")
    def insert(text):
        if field.selection_present():
            field.delete("sel.first","sel.last")
        field.insert("insert",text)
        field.focus_set()
    for i,key in enumerate(("date","show","venue","city","state","country")):
        for j,s in enumerate((key,key.upper())):
            text = "%"+s+"%"
            button(w,text,lambda t=text:insert(t),20+i*95,101+j*36,89)
    label(w,"Optional text: %city%{, %state%}     ·     %show% includes the venue and location.",20,171,564,"muted")
    label(w,"Preview",20,199,564,"bold")
    examples = [label(w,"",20,224+i*24,564,"muted") for i in range(3)]
    def update(*_):
        try:
            values = [features.folder(var.get(), title) for title in EXAMPLES]
            ok.change(enabled=True)
        except ValueError as exc:
            values = [str(exc), "", ""]
            ok.change(enabled=False)
        for row,value in zip(examples,values):
            row.configure(text=value)
    button(w,"Restore default",lambda:var.set(features.DEFAULT),20,318,130)
    ok = button(w,"Apply",lambda:(pattern.set(var.get() or features.DEFAULT),w.destroy()),386,318,95,"primary")
    button(w,"Cancel",w.destroy,489,318,95)
    var.trace_add("write",update)
    update()
    field.focus_set()


def manager(app, root, routes):
    w = app.dialog("Tour folders",width=808,height=565,resize=True)
    w.minsize(716,440)
    tours = sorted(set(core.TOURS.values())|set(routes))
    assigned, suggested = routes.copy(), {}
    label(w,"Tour folders",18,11,-200,"bold")
    label(w,"Review the suggestions or double-click a tour to choose its folder.",18,38,-36,"muted")
    table = place(Grid(w,{"Tour":270,"Status":102,"Recording subfolder":340},
                       weights={"Recording subfolder":1},multiple=False),18,72,-36,-226)
    path = label(w,"",18,-151,-36,"muted")
    total = label(w,"",18,-112,-420,"muted")
    label(w,"Unassigned tours use the recording folder. Existing files stay where they are.",18,-77,-36,"muted")

    def selection():
        names = table.selection()
        tour = names[0] if names else ""
        sub = assigned.get(tour) or suggested.get(tour)
        path.configure(text=str(root/sub) if sub else "Recording folder    "+str(root))
        clear.change(enabled=bool(sub))
        choose.change(enabled=bool(names))

    def render():
        rows = {t:{"Tour":t, "Status":"Assigned" if t in assigned else "Suggested" if t in suggested else "Unassigned",
                   "Recording subfolder":assigned.get(t) or suggested.get(t) or "—"} for t in tours}
        table.set_rows(rows)
        if not table.selection() and tours:
            table.selection_set(tours[0])
        total.configure(text=f"{len(assigned)} assigned    ·    {len(suggested)} suggested")

    def find():
        suggested.clear()
        suggested.update(features.suggestions(root, set(tours)-set(assigned)))
        render()

    def assign():
        if not table.selection():
            return
        tour = table.selection()[0]
        dest = filedialog.askdirectory(parent=w,initialdir=root/(assigned.get(tour) or suggested.get(tour,"")),title=f"Choose a folder for {tour}")
        if dest:
            chosen = Path(dest).resolve()
            if chosen == root or not chosen.is_relative_to(root):
                app.info("Choose a subfolder inside the recording folder.")
                return
            assigned[tour] = str(chosen.relative_to(root))
            suggested.pop(tour,None)
            render()

    def reset(all_rows=False):
        for t in tours if all_rows else table.selection():
            assigned.pop(t,None)
            suggested.pop(t,None)
        render()

    def apply():
        routes.clear()
        routes.update({**suggested, **assigned})
        w.destroy()
    button(w,"Find folders",find,-158,12,140)
    choose = button(w,"Choose folder…",assign,-400,-115,122)
    clear = button(w,"Clear",reset,-270,-115,122)
    button(w,"Clear all",lambda:reset(True),-140,-115,122)
    button(w,"Apply",apply,-222,-44,98,"primary")
    button(w,"Cancel",w.destroy,-116,-44,98)
    table.changed, table.enter = selection, assign
    find()


def storage_info(app, compact=False):
    path = app.store/"reader.sqlite"
    if not path.exists():
        return (0,0,0,0,0)
    db = sqlite3.connect(path)
    try:
        refs = {url for row in db.execute("SELECT images FROM pages") for url in json.loads(row[0])}
        imgs = {r[0] for r in db.execute("SELECT url FROM images")}
        unused = imgs-refs
        if compact:
            with db:
                db.executemany("DELETE FROM images WHERE url=?", [(url,) for url in unused])
            db.execute("VACUUM")
            imgs -= unused
            unused.clear()
        space = db.execute("PRAGMA freelist_count").fetchone()[0]*db.execute("PRAGMA page_size").fetchone()[0]
        return db.execute("SELECT count(*) FROM pages").fetchone()[0], len(imgs), path.stat().st_size, len(unused), space
    finally:
        db.close()


def storage_page(app,page):
    label(page,"Offline reader",20,16,456,"bold")
    label(page,"Wiki checks save articles and images for offline use.",20,43,456,"muted")
    rows = []
    for i, caption in enumerate(("Saved pages","Unique images","Database size","Unused images","Reusable space")):
        label(page, caption,20,84+30*i,267,"muted")
        rows.append(label(page,"",289,84+30*i,185,"bold",anchor="e"))
    rule(page,244)
    label(page,"Free up disk space",20,258,456,"bold")
    label(page,"The Reader reuses empty space. Compact the database to",20,286,456,"muted")
    label(page,"remove unused images and free up space on disk.",20,306,456,"muted")
    def refresh(compact=False):
        try:
            stats = storage_info(app, compact)
        except sqlite3.Error as exc:
            app.info(str(exc))
            return
        for i,v in enumerate(stats):
            rows[i].configure(text=features.size(v) if i in (2,4) else str(v))
        clean.change(enabled=bool(stats[3] or stats[4]))
    def confirm():
        dialog = app.dialog("Compact database", width=460, height=154)
        label(dialog, "Remove unused images and reclaim space?", 20, 15, 420, "bold")
        label(dialog, "Saved pages and their images will stay available.", 20, 50, 420)
        button(dialog,"Compact",lambda:(dialog.destroy(),refresh(True)),192,106,120,"primary")
        button(dialog,"Cancel",dialog.destroy,320,106,120).focus_set()
    clean = button(page,"Compact database…",confirm,20,343,146)
    button(page,"Refresh",refresh,175,343,146)
    button(page,"Open app data folder",lambda:app.open_path(app.store),330,343,146)
    return refresh


def report(app):
    w = app.dialog("Collection status", width=742,height=456,resize=True)
    w.minsize(580,375)
    label(w,app.status,20,14,-40,"bold")
    summary = label(w,"",20,41,-40,"muted")
    last = label(w,"",20,65,-40,"muted")
    rule(w,95)
    label(w,"Offline reader",20,107,-40,"bold")
    cached = label(w,"",20,132,-40,"muted")
    label(w,"Details",20,169,-40,"bold")
    body = text_box(w,20,196,-40,-259)
    def refresh():
        try:
            pages, images, size, *_ = storage_info(app)
            cached.configure(text=f"{pages} pages    ·    {images} images    ·    {features.size(size)}")
        except sqlite3.Error as exc:
            cached.configure(text=str(exc))
        summary.configure(text=f"{len(app.records)} recordings    ·    {len(app.found)} on disk    ·    {len(app.queue.names)} queued")
        last.configure(text=app.opts.get("last","Waiting for a successful online check"))
        details = [app.offline.progress, *app.offline.issues, "", f"Recording folder    {app.root}", "", *[f"{n}    {msg}" for n,msg in app.queue.errors.items()]]
        put(body,"\n".join(details))
        w.after(2000, refresh)
    def copy():
        app.copy("\n".join([app.status.get(), summary["text"], last["text"], cached["text"],body.get("1.0","end")]))
    button(w,"Copy report",copy,-372,-48,112)
    button(w,"Check now",app.check,-252,-48,112)
    button(w,"Close",w.destroy,-132,-48,112,"primary")
    refresh()


def text_box(w, x,y,width,height):
    p = w._root().skin
    box = place(tk.Text(w, font=p.regular, background=p.paper, foreground=p.ink, padx=10, pady=4,
                         highlightbackground=p.edge, highlightcolor=p.edge, highlightthickness=1,
                         borderwidth=0, wrap="word", state="disabled"),x,y,width-14,height)
    scroll = ttk.Scrollbar(w, command=box.yview)
    place(scroll, x+width-14, y, 14, height)
    box.configure(yscrollcommand=scroll.set)
    return box


def put(box,text):
    box.configure(state="normal")
    box.delete("1.0","end")
    box.insert("end",text)
    box.configure(state="disabled")



def review(app, result, options):
    moves, skipped = result
    w = app.dialog("Review moves", width=980, height=560, resize=True)
    w.minsize(768, 406)
    heading = label(w,"",20,13,-40,"bold")
    note = label(w,"",20,40,-40,"muted")
    table = place(Grid(w, {"Type":86,"Recording":300,"Current folder":220,"Destination / reason":310},
                       weights={"Recording":32,"Current folder":24,"Destination / reason":44}),20,73,-40,-215)
    details = text_box(w,20,-132,-40,70)
    editing = False

    def change():
        ids = table.selection()
        selected.change(enabled=not editing and any(i.isdigit() for i in ids))
        if not ids:
            put(details,"" if moves or skipped else "No moves remaining.")
        elif ids[0].isdigit():
            _,src,dst,_ = moves[int(ids[0])]
            put(details,f"From     {src.relative_to(app.root)}\nTo          {dst.relative_to(app.root)}")
        else:
            put(details,skipped[int(ids[0][1:])])

    def refresh(message=""):
        rows = {}
        for i,reason in enumerate(skipped):
            name, sep, why = reason.rpartition(" — ")
            rows[f"s{i}"] = {"Type":"Skipped", "Recording":name if sep else reason, "Destination / reason":why if sep else "Duplicate or destination in use"}
        for i,(name,src,dst,_) in enumerate(moves):
            kind = "Folder" if src.is_dir() else "ZIP"
            if src.name not in (name,name[:-4]):
                kind = "By date"
            child = dst.parent.is_relative_to(src.parent) and src.parent != app.root
            rows[str(i)] = {"Type":kind, "Recording":src.name,
                            "Current folder":str(src.parent.relative_to(app.root)) if src.parent != app.root else "Recording folder",
                            "Destination / reason":"+  "+str(dst.parent.relative_to(src.parent)) if child else str(dst.parent.relative_to(app.root))}
        items = "item" if len(moves) == 1 else "items"
        issues = "issue" if len(skipped) == 1 else "issues"
        heading.configure(text=f"{message}{len(moves)} {items} to move    ·    {len(skipped)} {issues}     ·     {app.root}")
        key = "Command" if MAC else "Ctrl"
        note.configure(text=f"Use {key} or Shift to select multiple rows. A + marks a subfolder inside the current folder."
                       if moves else "Only skipped items remain." if skipped else "No moves remaining.")
        table.selection_set([])
        table.set_rows(rows)
        if moves and not message:
            table.selection_set("0")
        all_btn.change(enabled=bool(moves))
        if not moves:
            selected.place_forget()
            all_btn.place_forget()

    def apply(every=False):
        nonlocal editing
        if app.busy or editing:
            return
        ids = set(range(len(moves))) if every else {int(i) for i in table.selection() if i.isdigit()}
        batch = [m for i,m in enumerate(moves) if i in ids]
        if not batch:
            return
        confirm = app.dialog("Confirm move", w,460,170)
        count = len(batch)
        text = f"Move all {count} listed" if every else f"Move {count} selected"
        label(confirm,text+(" items?" if count!=1 else " item?"),20,16,420,"bold")
        inferred = sum(src.name not in (n,n[:-4]) for n,src,_,_ in batch)
        label(confirm, f"Matched by date only: {inferred}. No files will be replaced." if inferred else
              "Existing files will never be replaced.",20,48,420)
        label(confirm,"Canceling Settings will not undo these moves.",20,72,420)
        def start():
            nonlocal editing
            confirm.destroy()
            editing = True
            note.configure(text="Moving recordings…")
            for b in (selected,all_btn,close):
                b.change(enabled=False)
            def done(errors):
                nonlocal editing
                editing = False
                close.change(enabled=True)
                moves[:] = [m for i,m in enumerate(moves) if i not in ids]
                skipped.extend(errors)
                refresh(f"Moved {count-len(errors)}    ·    ")
                app.rescan()
            app.run("Moving…", lambda:core.relocate(app.root, app.records, options, batch),done)
        button(confirm,"Move",start,192,122,120,"primary")
        button(confirm,"Cancel",confirm.destroy,320,122,120).focus_set()
    selected = button(w,"Move selected…",apply,-408,-48,124,"primary")
    all_btn = button(w,"Move all…",lambda:apply(True),-276,-48,124)
    close = button(w,"Close",w.destroy,-144,-48,124)
    w.protocol("WM_DELETE_WINDOW",close.invoke)
    w.bind("<Escape>",lambda _:close.invoke())
    table.changed = change
    refresh()
    return w,table


def zip_review(app, root, result):
    from threading import Event
    from collections import deque
    items, skipped = result
    delete = app.opts.get("extract") and app.opts.get("delete")
    app.bulk = w = app.dialog("Find and extract ZIPs",width=980,height=560,resize=True,modal=False)
    w.minsize(768,406)
    head = label(w,"",20,13,-40,"bold")
    notice = ("Originals will be deleted only after verification." if delete else "Originals will be kept.")
    label(w,"All collection folders included. "+notice,20,40,-40,"muted")
    table = place(Grid(w,{"Type":86,"Recording":300,"Current folder":220,"Extracted folder / reason":310},
                       weights={"Recording":32,"Current folder":24,"Extracted folder / reason":44}),20,73,-40,-215)
    details = text_box(w,20,-132,-40,70)
    stop = Event()
    working = False

    def change():
        ids = table.selection()
        selected.change(enabled=not working and any(i.isdigit() for i in ids))
        if not ids:
            put(details,"")
        elif ids[0].isdigit():
            path = items[int(ids[0])][0].relative_to(root)
            put(details,f"ZIP       {path}\nFolder   {path.with_suffix('')}")
        else:
            put(details,skipped[int(ids[0][1:])])

    def refresh(prefix=""):
        rows={}
        for i,reason in enumerate(skipped):
            file,_,why=reason.rpartition(" — ")
            rows[f"s{i}"]={"Type":"Skipped","Recording":file,"Extracted folder / reason":why}
        for i,(path,_) in enumerate(items):
            rows[str(i)]={"Type":"ZIP","Recording":path.name,
                          "Current folder":str(path.parent.relative_to(root)) if path.parent!=root else "Recording folder",
                          "Extracted folder / reason":path.stem}
        table.selection_set([])
        table.set_rows(rows)
        if items:
            table.selection_set("0")
        head.configure(text=f"{prefix}{len(items)} to extract    ·    {len(skipped)} issues    ·    {root}")
        all_btn.change(enabled=bool(items))
        close.change(caption="Close",enabled=True)
        if not items:
            put(details,"No ZIPs remaining. Existing destination folders are skipped.")

    def leave():
        if working:
            stop.set()
            close.change(enabled=False,caption="Stopping…")
        else:
            w.destroy()

    def confirm(every=False):
        if working or app.busy:
            return
        ids = set(range(len(items))) if every else {int(i) for i in table.selection() if i.isdigit()}
        if not ids:
            return
        batch = [it for i,it in enumerate(items) if i in ids]
        dialog = app.dialog("Confirm extraction",w,460,170)
        noun = "ZIP" if len(ids)==1 else "ZIPs"
        label(dialog,f"Extract {len(ids)} {'listed' if every else 'selected'} {noun}?",20,16,420,"bold")
        label(dialog,"Each ZIP gets a folder beside it. Existing files are skipped.",20,48,420)
        label(dialog,notice,20,72,420,"bold" if delete else "ink")
        def begin():
            nonlocal working
            dialog.destroy()
            working=app.extracting=True
            stop.clear()
            close.change(caption="Stop after ZIP")
            for b in (selected,all_btn):
                b.change(enabled=False)
            progress=deque(maxlen=1)
            def work():
                errors=[]
                finished=set()
                for path,stamp in batch:
                    if stop.is_set():
                        break
                    def update(stage, name, file, archive):
                        selection = min(99, (len(finished)*100 + archive)//len(batch))
                        progress.append(f"Selection {selection}%    ·    ZIP {len(finished)+1} of {len(batch)}  {archive}%"
                                        f"    ·    File {file}%    ·    {stage} {name}    ·    {path.name}")
                    update("Opening", path.name, 0, 0)
                    try:
                        core.extract_checked(root,path,stamp,delete,update)
                    except Exception as exc:
                        errors.append(f"{path.relative_to(root)} — {exc}")
                    finished.add(path)
                return finished,errors
            def poll():
                if progress:
                    head.configure(text=progress.pop())
                if not future.done():
                    w.after(150,poll)
                else:
                    done(future.result())
            def done(result):
                nonlocal working
                working=app.extracting=False
                finished,errors=result
                table.selection_set([])
                items[:]=[it for it in items if it[0] not in finished]
                skipped.extend(errors)
                prefix = "Selection 100%    ·    " if len(finished) == len(batch) else "Stopped    ·    "
                refresh(prefix + f"Extracted {len(finished)-len(errors)}    ·    ")
                def rescan():
                    if app.busy:
                        app.win.after(250, rescan)
                    else:
                        app.rescan()
                rescan()
            future = app.archive_pool.submit(work)
            poll()
        button(dialog,"Extract",begin,192,122,120,"primary")
        button(dialog,"Cancel",dialog.destroy,320,122,120).focus_set()
    selected=button(w,"Extract selected…",confirm,-408,-48,124,"primary")
    all_btn=button(w,"Extract all…",lambda:confirm(True),-276,-48,124)
    close=button(w,"Close",leave,-144,-48,124)
    w.protocol("WM_DELETE_WINDOW",leave)
    w.bind("<Escape>",lambda _:leave())
    table.changed=change
    refresh()
    return w,table

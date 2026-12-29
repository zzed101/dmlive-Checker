"""The app's 96 dpi design grid, palette and owner-drawn controls (src/ui/base.rs)."""
from functools import lru_cache
import sys
import tkinter as tk
from tkinter import font, ttk
import subprocess

MAC = sys.platform == "darwin"
MOD = "Command" if MAC else "Control"
RIGHT = ("<Button-2>", "<Button-3>", "<Control-Button-1>") if MAC else ("<Button-3>",)
DARK = "19181c 27262b eeeeef c0bcc7 46444c c39af7 73d994 e7a37c 35333c 211f25 533b71 65626c 36353a 494052 70429e 9670bd 804eae 9a97a1"
LIGHT = "ffffff ecebed 19181b 45424a c3bfc9 6935a2 156c38 913b17 e0dee4 f6f5f8 deccef a6a3ab f8f8f8 e8def4 683c94 562b88 804eae 737077"
KEYS = "paper surface ink muted line blue green amber header alternate select edge face hover primary border hot disabled".split()


class Style:
    def __init__(self, win):
        self.win = win
        win.skin = self
        self.style = ttk.Style(win)
        self.style.theme_use("clam")
        families = set(font.families(win))
        family = next((f for f in ("Segoe UI", "Helvetica Neue", "Liberation Sans", "Noto Sans")
                       if f in families), "DejaVu Sans")
        self.regular = font.Font(root=win, family=family, size=-12)
        self.bold = font.Font(root=win, family=family, size=-12, weight="bold")
        win.option_add("*Font", self.regular)
        self.mode = ""

    def apply(self, mode):
        if mode == "System":
            try:
                cmd = (["defaults", "read", "-g", "AppleInterfaceStyle"] if MAC
                       else ["gsettings", "get", "org.gnome.desktop.interface", "color-scheme"])
                mode = "Dark" if "dark" in subprocess.check_output(cmd, stderr=subprocess.DEVNULL, timeout=1).decode().lower() else "Light"
            except (OSError, subprocess.SubprocessError):
                mode = "Light"
        if self.mode == mode:
            return
        self.mode = mode
        for key, value in zip(KEYS, (DARK if mode == "Dark" else LIGHT).split()):
            setattr(self, key, "#" + value)
        s = self.style
        s.configure(".", font=self.regular, background=self.surface, foreground=self.ink,
                    fieldbackground=self.paper, bordercolor=self.edge, lightcolor=self.edge,
                    darkcolor=self.edge, troughcolor=self.paper, arrowcolor=self.ink,
                    selectbackground=self.select, selectforeground=self.ink, insertcolor=self.ink)
        for tag in ("ink", "blue", "muted", "green", "amber"):
            s.configure(tag+".TLabel", foreground=getattr(self, tag))
        s.configure("bold.TLabel", font=self.bold, foreground=self.ink)
        s.configure("Rule.TFrame", background=self.line)
        s.configure("TEntry", padding=3, borderwidth=1)
        s.map("TEntry", bordercolor=[("focus", self.blue)])
        s.configure("TProgressbar", background=self.primary, troughcolor=self.paper, borderwidth=0)
        s.configure("TScrollbar", background=self.edge, troughcolor=self.paper, arrowsize=13,
                    lightcolor=self.edge, darkcolor=self.edge, bordercolor=self.paper, arrowcolor=self.muted)
        s.map("TScrollbar", background=[("active", self.muted)])
        self.refresh(self.win)

    def refresh(self, widget):
        if isinstance(widget, (tk.Tk, tk.Toplevel)):
            widget.configure(background=self.surface)
        if isinstance(widget, (Button, Grid)):
            widget.paint()
        if isinstance(widget, tk.Text):
            widget.configure(background=self.paper, foreground=self.ink, selectbackground=self.select,
                             selectforeground=self.ink, highlightbackground=self.edge, insertbackground=self.ink)
        for child in widget.winfo_children():
            self.refresh(child)

    @lru_cache(maxsize=16384)
    def fit(self, text, width, bold=False):
        f = self.bold if bold else self.regular
        if width <= 5:
            return ""
        if f.measure(text) <= width:
            return text
        lo, hi = 0, len(text)
        while lo < hi:
            mid = (hi + lo + 1)//2
            if f.measure(text[:mid]+"…") <= width:
                lo = mid
            else:
                hi = mid-1
        return text[:lo]+"…"


def place(widget, x, y, width, height=28):
    """Negative coordinates and extents are anchored to the opposite edge."""
    widget.place(x=x, y=y, width=width, height=height, relx=int(x < 0), rely=int(y < 0),
                 relwidth=int(width <= 0), relheight=int(height <= 0))
    return widget


def switch_page(pages, target):
    """Keep the views mapped. Aqua Tk can leave blank controls after remapping."""
    def tab_order(parent, active):
        for child in parent.winfo_children():
            if isinstance(child, tk.Toplevel):
                continue
            if isinstance(child, (Button, tk.Canvas, ttk.Entry, ttk.Spinbox, tk.Text, ttk.Scrollbar)):
                if not hasattr(child, "_takefocus"):
                    child._takefocus = child.cget("takefocus")
                enabled = int(child.enabled) if isinstance(child, Button) else child._takefocus
                child.configure(takefocus=enabled if active else 0)
                child._inactive = not active
            tab_order(child, active)
    for page in pages:
        tab_order(page, page == target)
    target.lift()


def label(parent, text, x, y, width, kind="ink", height=22, anchor="w"):
    opts = {"textvariable": text} if isinstance(text, tk.Variable) else {"text": text}
    if kind == "bold":
        opts["font"] = parent._root().skin.bold
    return place(ttk.Label(parent, style=kind+".TLabel", anchor=anchor, **opts), x, y, width, height)


def rule(parent, y, inset=20):
    return place(ttk.Frame(parent, style="Rule.TFrame"), inset, y, -2*inset, 1)


def entry(parent, var, x, y, width, height=26, hint=""):
    edit = place(ttk.Entry(parent, textvariable=var), x, y, width, height)
    if hint:
        skin = edit._root().skin
        cue = tk.Label(edit, text=hint, anchor="w", padx=0, borderwidth=0)
        cue.bind("<Button-1>", lambda _: edit.focus_set())
        def refresh(*_):
            if var.get() or edit.focus_get() == edit:
                cue.place_forget()
            else:
                cue.configure(bg=skin.paper, fg=skin.muted)
                cue.place(x=4, y=2, relwidth=1, width=-8, relheight=1, height=-4)
        edit.bind("<FocusIn>", refresh)
        edit.bind("<FocusOut>", refresh)
        edit.bind("<<ThemeChanged>>", refresh)
        var.trace_add("write", refresh)
        refresh()
    return edit


class Button(tk.Canvas):
    def __init__(self, parent, text, command, kind="normal", var=None):
        super().__init__(parent, takefocus=1, highlightthickness=0, borderwidth=0, width=1, height=1)
        self.skin = self._root().skin
        self.caption, self.command, self.kind, self.var = text, command, kind, var
        self.enabled = True
        self.active = self.hot = self.pressed = self.focused = False
        for key, attr, value in [("<Enter>", "hot", True), ("<Leave>", "hot", False),
                                 ("<FocusIn>", "focused", True), ("<FocusOut>", "focused", False),
                                 ("<ButtonPress-1>", "pressed", True)]:
            self.bind(key, lambda _, a=attr, v=value: self.change(**{a: v}))
        self.bind("<ButtonRelease-1>", self.release)
        self.bind("<Configure>", self.paint)
        for key in ("<Return>", "<space>"):
            self.bind(key, self.activate)
        if var is not None:
            token = var.trace_add("write", self.paint)
            self.bind("<Destroy>", lambda _: var.trace_remove("write", token))

    def change(self, **kw):
        if any(getattr(self, k) != v for k, v in kw.items()):
            self.__dict__.update(kw)
            self.configure(takefocus=int(self.enabled and not getattr(self,"_inactive",False)))
            self.paint()

    def activate(self, _):
        self.invoke()
        return "break"

    def release(self, e):
        armed = self.pressed
        self.change(pressed=False)
        if armed and 0 <= e.x < self.winfo_width() and 0 <= e.y < self.winfo_height():
            self.invoke()

    def invoke(self):
        if self.enabled:
            if self.kind == "check":
                self.var.set(not self.var.get())
            if self.command:
                self.command()

    def paint(self, *_):
        p = self.skin
        w, h = self.winfo_width(), self.winfo_height()
        if w <= 1 or h <= 1:
            return
        self.delete("all")
        kind = self.kind
        hot = self.enabled and self.hot
        primary = kind == "primary" and self.enabled
        focus = self.enabled and self.focused
        fg = p.ink
        border = None
        bold = False
        x, anchor, space = w//2, "center", w-6
        text = self.caption
        if kind == "tab":
            bg = p.hover if hot else p.paper if self.active else p.surface
            fg = p.blue if self.active else p.muted
            bold = True
            if self.active:
                self.create_rectangle(6, h-3, w-6, h, width=0, fill=p.blue)
        elif kind == "check":
            bg = p.surface
            x, anchor, space = 20, "w", w-20
            y = h//2-7
            self.create_rectangle(0, y, 13, y+13, outline=p.blue if hot or focus else p.edge,
                                  fill=p.primary if self.var.get() and self.enabled else p.paper if self.enabled else p.surface)
            if self.var.get():
                self.create_line(3, y+7, 6, y+10, 11, y+4, fill="white" if self.enabled else p.disabled, width=1.5)
        elif kind == "combo":
            bg, border = p.paper, p.blue if hot or focus else p.edge
            x, anchor, space = 6, "w", w-25
            text = self.var.get()
            self.create_line(w-14, h//2-2, w-10, h//2+2, w-6, h//2-2, fill=p.ink)
        else:
            border = p.border if primary else p.edge
            bg = (p.hot if hot else p.primary) if primary else (p.hover if hot else p.face)
            if primary:
                fg = "white"
        if self.enabled and self.pressed and kind != "check":
            bg, fg = p.select, p.ink
        self.configure(background=bg)
        if border:
            self.create_rectangle(0, 0, w-1, h-1, outline=border)
        self.create_text(x, h//2, anchor=anchor, fill=fg if self.enabled else p.disabled,
                         font=p.bold if bold else p.regular, text=p.fit(text, space, bold))
        if focus and kind != "combo":
            self.create_rectangle(3, 3, w-4, h-4, outline=fg, dash=(1, 2))


def button(parent, text, fn, x, y, width, kind="normal", height=28):
    return place(Button(parent, text, fn, kind), x, y, width, height)


def check(parent, text, var, x, y, width, fn=None):
    return place(Button(parent, text, fn, "check", var), x, y, width, 24)


def spinner(parent, var, x, y, width, low, high, fn=None):
    def commit(*_):
        try:
            n = int(var.get())
        except (ValueError, tk.TclError):
            n = low
        var.set(max(low, min(n, high)))
        if fn:
            fn()
    spin = ttk.Spinbox(parent, textvariable=var, from_=low, to=high, justify="center", command=commit)
    spin.bind("<FocusOut>", commit)
    spin.bind("<Return>", commit)
    return place(spin, x, y, width, 24)


class Combo(Button):
    def __init__(self, parent, var, values, fn, x, y, width):
        super().__init__(parent, "", self.open, "combo", var)
        self.values, self.fn = values, fn
        self.bind("<Down>", self.activate)
        self.bind("<Up>", self.activate)
        place(self, x, y, width, 25)

    def open(self):
        def choose(index):
            self.var.set(self.values[index])
            if self.fn:
                self.fn()
        popup(self, [(v, lambda i=i: choose(i)) for i, v in enumerate(self.values)],
              self.winfo_rootx(), self.winfo_rooty()+self.winfo_height(),
              self.winfo_width(), self.values.index(self.var.get()) if self.var.get() in self.values else 0)


def popup(owner, items, x, y, width=0, current=0):
    """List and context menus share the same focus and modal-grab handling."""
    p = owner._root().skin
    previous = owner.grab_current()
    old_focus = owner.focus_get()
    top = tk.Toplevel(owner.winfo_toplevel(), bg=p.edge)
    top.withdraw()
    top.overrideredirect(True)
    is_combo = bool(width)
    width = width or max(156, max(p.regular.measure(s) for s, _ in items)+46)
    visible = min(12 if is_combo else 24, len(items))
    box = tk.Listbox(top, bg=p.paper if is_combo else p.surface, fg=p.ink, borderwidth=0,
                     highlightthickness=0, font=p.regular, activestyle="none", exportselection=False,
                     selectbackground=p.select, selectforeground=p.ink, selectborderwidth=2)
    for i, (s, action) in enumerate(items):
        if not s:
            s = "─" * max(1, (width-18)//max(1,p.regular.measure("─")))
        box.insert("end", " "+s)
        if not action:
            box.itemconfigure(i, foreground=p.disabled)
    box.configure(height=visible)
    h = box.winfo_reqheight()
    scroll = len(items) > visible
    if scroll:
        bar = ttk.Scrollbar(top, command=box.yview)
        box.configure(yscrollcommand=bar.set)
        place(bar, -16, 1, 15, -2)
    place(box, 1, 1, -17 if scroll else -2, -2)
    x = max(0, min(x, top.winfo_screenwidth()-width))
    if y+h+2 > top.winfo_screenheight():
        y = max(0, y-h-(owner.winfo_height() if is_combo else 0)-2)
    top.geometry(f"{width}x{h+2}+{x}+{y}")
    top.deiconify()
    top.update_idletasks()
    box.selection_set(current)
    box.activate(current)
    box.see(current)
    top.grab_set()
    box.focus_force()

    def close(action=None):
        top.destroy()
        if previous and previous.winfo_exists():
            previous.grab_set()
        if old_focus and old_focus.winfo_exists():
            old_focus.focus_set()
        if action:
            action()
        return "break"

    def pick(e):
        if not (0 <= e.x < box.winfo_width() and 0 <= e.y < box.winfo_height()):
            return close()
        idx = box.nearest(e.y)
        return close(items[idx][1])

    def hover(e):
        idx = box.nearest(e.y)
        box.selection_clear(0, "end")
        if items[idx][1]:
            box.selection_set(idx)
            box.activate(idx)
    top.bind("<Escape>", lambda _: close())
    top.bind("<ButtonPress-1>", lambda e: close() if e.widget == top else None)
    box.bind("<Motion>", hover)
    box.bind("<ButtonRelease-1>", pick)
    box.bind("<Return>", lambda _: close(items[box.index("active")][1]))
    def find(e):
        if e.char and e.char.isprintable():
            for i, (name, action) in enumerate(items):
                if action and name.casefold().startswith(e.char.casefold()):
                    box.see(i)
                    box.activate(i)
                    box.selection_clear(0, "end")
                    box.selection_set(i)
                    return "break"
    box.bind("<KeyPress>", find)


class Grid(ttk.Frame):
    """Fixed header and virtual rows. Keys, selection and widths survive a redraw."""
    header, row = 24, 22

    def __init__(self, parent, widths, visible=None, saved=None, weights=None, role="", multiple=True):
        super().__init__(parent)
        self.skin = self._root().skin
        self.defaults = list(visible or widths)
        self.widths = widths
        self.weights = weights or {}
        self.role, self.multiple = role, multiple
        self.saved = saved if saved is not None else {}
        self.columns = [k for k in self.saved.get("visible", []) if k in widths] or self.defaults.copy()
        self.manual = self.saved.get("widths", {}).copy()
        self.rows, self.keys, self.selected = {}, [], set()
        self.left = self.start = self.anchor = 0
        self.drag = self.pending = None
        self.sort = self.context = self.enter = self.changed = None
        self.placeholder = ""
        self.canvas = tk.Canvas(self, highlightthickness=0, borderwidth=0, takefocus=1)
        self.v = ttk.Scrollbar(self, orient="vertical", command=self.vertical)
        self.h = ttk.Scrollbar(self, orient="horizontal", command=self.horizontal)
        self.canvas.pack(fill="both", expand=True)
        self.canvas.bind("<Configure>", self.invalidate)
        self.canvas.bind("<Button-1>", self.press)
        self.canvas.bind("<B1-Motion>", self.motion)
        self.canvas.bind("<Motion>", self.cursor)
        self.canvas.bind("<ButtonRelease-1>", self.release)
        self.canvas.bind("<Double-1>", self.double)
        self.canvas.bind("<MouseWheel>", self.wheel)
        self.canvas.bind("<Shift-MouseWheel>", lambda e: self.wheel(e, True))
        for button_no in (4, 5):
            self.canvas.bind(f"<Button-{button_no}>", self.wheel)
        for key in RIGHT:
            self.canvas.bind(key, self.menu)
        for key in ("Up", "Down", "Home", "End", "Prior", "Next", "Return"):
            self.canvas.bind("<"+key+">", self.key)
        if multiple:
            self.canvas.bind("<"+MOD+"-a>", lambda _: self.selection_set(self.keys))
        self.spans = []
        self.page = 1

    def invalidate(self, *_):
        if not self.pending:
            self.pending = self.after_idle(self.paint)

    def geometry_for(self, width):
        keys = self.columns
        sizes = {k: max(42, self.manual.get(k, self.widths[k])) for k in keys}
        extra = max(0, width - sum(sizes.values()))
        if not self.manual:
            count = sum(self.weights.get(k, 0) for k in keys) or 1
            for k in keys:
                n = extra * self.weights.get(k, 0) // count
                sizes[k] += min(n, 110) if k == "Tour" else n
            best = max(keys, key=lambda k: self.weights.get(k, 0))
            sizes[best] += max(0, width-sum(sizes.values()))
        return sizes

    def paint(self):
        if self.pending:
            self.after_cancel(self.pending)
            self.pending = None
        c, p = self.canvas, self.skin
        w, h = c.winfo_width(), c.winfo_height()
        if w < 5 or h < 5:
            return
        c.configure(bg=p.paper)
        c.delete("all")
        count = len(self.keys)
        vw = vh = 0
        for _ in range(3):
            sizes = self.geometry_for(w-vw)
            total = sum(sizes.values())
            vh = 15 if total > w-vw else 0
            self.page = max(1, (h-vh-self.header)//self.row)
            vw = 15 if count > self.page else 0
        if vw:
            place(self.v, -vw, self.header, vw, -self.header-vh)
            self.v.lift()
        else:
            self.v.place_forget()
        if vh:
            place(self.h, 0, -vh, -vw, vh)
            self.h.lift()
        else:
            self.h.place_forget()
        self.start = min(self.start, max(0, count-self.page))
        self.left = min(self.left, max(0, total-w+vw))
        self.v.set(self.start/(count or 1), min(1, (self.start+self.page)/(count or 1)))
        self.h.set(self.left/total, min(1, (self.left+w-vw)/total))
        x = -self.left
        self.spans.clear()
        c.create_rectangle(0, 0, w, self.header, fill=p.header, width=0)
        for col in self.columns:
            right = x+sizes[col]
            self.spans.append((col, x, right))
            if right > 0 and x < w:
                c.create_text(x+5, self.header//2, anchor="w", text=p.fit(col, right-x-10, True), fill=p.ink, font=p.bold)
                c.create_line(right-1, 0, right-1, self.header, fill=p.line)
            x = right
        c.create_line(0, self.header-1, w, self.header-1, fill=p.line)
        if not count:
            c.create_text(w//2, (self.header+h)//2, text=self.placeholder, fill=p.muted, font=p.regular)
        for i in range(self.start, min(count, self.start+self.page+1)):
            key = self.keys[i]
            row = self.rows[key]
            y = self.header + (i-self.start)*self.row
            selected = key in self.selected
            bg = p.select if selected else p.alternate if i % 2 else p.paper
            c.create_rectangle(0, y, w, y+self.row, width=0, fill=bg)
            for col, x, right in self.spans:
                if x >= w or right <= 0:
                    continue
                value = row.get(col, "")
                bold = False
                color = p.ink
                if col == "Status":
                    bold = value.startswith("New")
                    color = p.blue if bold else p.green if value in ("ZIP", "Folder", "Folder + ZIP", "Finished") else (
                        p.amber if value in ("Missing", "Failed") else p.muted)
                elif col == "Type" and value == "Skipped":
                    color = p.amber
                elif col.startswith("Destination") and value.startswith("+  "):
                    color = p.green
                elif col == "Current folder" or value == "Unknown":
                    color = p.muted
                right_align = col.endswith(" size")
                c.create_text(right-5 if right_align else x+5, y+self.row//2, anchor="e" if right_align else "w",
                              text=p.fit(value, right-x-10, bold), font=p.bold if bold else p.regular,
                              fill=p.ink if selected else color)

    def set_rows(self, rows, placeholder=""):
        self.rows, self.keys = rows, list(rows)
        self.placeholder = placeholder
        self.selected.intersection_update(rows)
        self.anchor = min(max(0, len(rows)-1), self.anchor)
        if self.selected and getattr(self,"focus_index",0) >= len(rows):
            self.focus_index = self.keys.index(self.selection()[0])
        self.invalidate()
        if self.changed:
            self.changed()

    def selection(self):
        return tuple(k for k in self.keys if k in self.selected)

    def selection_set(self, keys):
        if isinstance(keys, str):
            keys = [keys]
        self.selected = set(keys).intersection(self.rows)
        self.invalidate()
        if self.changed:
            self.changed()

    def get_children(self):
        return tuple(self.keys)

    def choose(self, i, state):
        if not 0 <= i < len(self.keys):
            return
        if self.multiple and state & 1:
            lo, hi = sorted((i, self.anchor))
            self.selection_set(self.keys[lo:hi+1])
        else:
            self.anchor = i
            if self.multiple and state & (8 if MAC else 4):
                self.selection_set(self.selected ^ {self.keys[i]})
            else:
                self.selection_set(self.keys[i])
        self.focus_index = i
        self.start = max(0, min(i, max(self.start, i-self.page+1)))

    def key(self, e):
        if not self.keys:
            return
        i = getattr(self, "focus_index", 0)
        if e.keysym == "Return":
            if self.enter and self.selected:
                self.enter()
            return "break"
        dest = {"Down": i+1, "Up": i-1, "Home": 0, "End": len(self.keys)-1,
                "Next": i+self.page, "Prior": i-self.page}[e.keysym]
        self.choose(max(0, min(dest, len(self.keys)-1)), e.state & 1)
        return "break"

    def vertical(self, mode, n, unit=""):
        self.start = max(0, int(len(self.keys)*float(n)+.5) if mode == "moveto"
                         else self.start + int(n)*(self.page if unit == "pages" else 1))
        self.invalidate()

    def horizontal(self, mode, n, unit=""):
        self.left = max(0, int((self.spans[-1][2]+self.left)*float(n)) if mode == "moveto"
                        else self.left + int(n)*(self.winfo_width() if unit == "pages" else 32))
        self.invalidate()

    def wheel(self, e, across=False):
        delta = 3 if e.num == 4 else -3 if e.num == 5 else e.delta if MAC else e.delta//40
        (self.horizontal if across else self.vertical)("scroll", -delta)
        return "break"

    def hit(self, x, divider=False):
        return next((k for k, left, right in self.spans
                     if (abs(right-x) < 5 if divider else left <= x < right)), None)

    def cursor(self, e):
        self.canvas.configure(cursor="sb_h_double_arrow" if e.y < self.header and self.hit(e.x, True) else "")

    def press(self, e):
        self.canvas.focus_set()
        if e.y >= self.header:
            self.drag = None
            self.choose(self.start + (e.y-self.header)//self.row, e.state)
            return
        edge = self.hit(e.x, True)
        col = edge or self.hit(e.x)
        widths = {k: right-left for k,left,right in self.spans}
        self.drag = (col, edge, e.x, widths) if col else None

    def motion(self, e):
        if self.drag:
            col, edge, x, widths = self.drag
            if edge:
                self.manual = dict(widths)
                self.manual[col] = max(42, widths[col]+e.x-x)
                self.invalidate()

    def release(self, e):
        if self.drag:
            col, edge, x, widths = self.drag
            self.drag = None
            target = self.hit(e.x)
            if not edge and col == target and self.sort:
                self.sort(col)
            elif not edge and target and col != target:
                i = self.columns.index(target)
                self.columns.remove(col)
                self.columns.insert(i, col)
            self.remember()

    def double(self, e):
        if e.y < self.header:
            col = self.hit(e.x, True)
            if col:
                self.manual = {k: right-left for k,left,right in self.spans}
                self.manual[col] = min(900, max([self.skin.bold.measure(col)+14] +
                    [self.skin.regular.measure(row.get(col, ""))+14 for row in self.rows.values()]))
                self.remember()
        elif self.enter:
            self.choose(self.start+(e.y-self.header)//self.row, 0)
            if self.start+(e.y-self.header)//self.row < len(self.keys):
                self.enter()

    def remember(self):
        self.saved.update(visible=self.columns.copy(), widths=self.manual.copy())
        self.invalidate()

    def toggle(self, col):
        if col is None:
            self.columns = self.defaults.copy()
            self.manual = {}
        elif col == "":
            self.manual = {}
        elif col not in self.columns:
            self.columns.append(col)
        elif len(self.columns) > 1:
            self.columns.remove(col)
        self.remember()
        if self.changed:
            self.changed()

    def menu(self, e):
        if e.y < self.header:
            items = [(("✓  " if k in self.columns else "    ")+k, lambda k=k: self.toggle(k)) for k in self.widths]
            items.extend([("Fit columns", lambda: self.toggle("")), ("Reset columns", lambda: self.toggle(None))])
            popup(self, items, e.x_root, e.y_root)
        elif self.context:
            i = self.start + (e.y-self.header)//self.row
            if i < len(self.keys):
                if self.keys[i] not in self.selected:
                    self.choose(i, 0)
                self.context(e)
        return "break"


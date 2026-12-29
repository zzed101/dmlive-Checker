"""Exercise the desktop UI in an isolated profile on a hosted runner."""
import sys
import tkinter as tk
from pathlib import Path
import subprocess
import ctypes
import checker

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
    else:
        subprocess.run(["import", "-window", str(window.winfo_id()), str(path)], check=True)
    assert path.stat().st_size > 4000, path


win = tk.Tk()
app = checker.Checker(win, True)
win.tk.call("after", "cancel", win.tk.call("after", "info")[0])
snap(win, "recordings")
app.close()

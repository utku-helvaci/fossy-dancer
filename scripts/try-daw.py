"""Uses the plugin in REAPER on a Mac: the chord wheels with all mouse buttons, and the keyboard."""
import importlib.util
import os
import shutil
import subprocess
import sys
import time

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("try_app", os.path.join(here, "try-app.py"))
desk = importlib.util.module_from_spec(spec)
spec.loader.exec_module(desk)
Q = desk.Quartz
BUTTONS = {
    "left": (Q.kCGMouseButtonLeft, Q.kCGEventLeftMouseDown, Q.kCGEventLeftMouseDragged, Q.kCGEventLeftMouseUp),
    "right": (Q.kCGMouseButtonRight, Q.kCGEventRightMouseDown, Q.kCGEventRightMouseDragged, Q.kCGEventRightMouseUp),
    "middle": (Q.kCGMouseButtonCenter, Q.kCGEventOtherMouseDown, Q.kCGEventOtherMouseDragged, Q.kCGEventOtherMouseUp),
}


def send(kind, x, y, button, shift=False, clicks=1):
    event = Q.CGEventCreateMouseEvent(None, kind, (x, y), button)
    Q.CGEventSetIntegerValueField(event, Q.kCGMouseEventClickState, clicks)
    if shift:
        Q.CGEventSetFlags(event, Q.kCGEventFlagMaskShift)
    Q.CGEventPost(Q.kCGHIDEventTap, event)


def drag(x0, y0, x1, y1, name="left", shift=False):
    button, down, dragged, up = BUTTONS[name]
    desk.move(x0, y0)
    time.sleep(0.3)
    send(down, x0, y0, button, shift)
    time.sleep(0.2)
    for step in range(1, 41):
        send(dragged, x0 + (x1 - x0) * step / 40, y0 + (y1 - y0) * step / 40, button, shift)
        time.sleep(1 / 60)
    time.sleep(0.3)
    send(up, x1, y1, button, shift)
    time.sleep(0.8)


def double(x, y, name):
    button, down, _, up = BUTTONS[name]
    desk.move(x, y)
    time.sleep(0.3)
    for clicks in (1, 2):
        send(down, x, y, button, clicks=clicks)
        time.sleep(0.05)
        send(up, x, y, button, clicks=clicks)
        time.sleep(0.08)
    time.sleep(0.8)


def key(code, flags=0):
    for down in (True, False):
        event = Q.CGEventCreateKeyboardEvent(None, code, down)
        Q.CGEventSetFlags(event, flags)
        Q.CGEventPost(Q.kCGHIDEventTap, event)
        time.sleep(0.08)


CMD, ALT, SHIFT = Q.kCGEventFlagMaskCommand, Q.kCGEventFlagMaskAlternate, Q.kCGEventFlagMaskShift
CODES = {"a": 0, "s": 1, "g": 5, "b": 11, "q": 12, "e": 14, "r": 15, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "p": 35, "m": 46, " ": 49, "c": 8}


def write(text):
    for letter in text:
        key(CODES[letter])
    time.sleep(0.5)


def all_windows():
    found = []
    options = Q.kCGWindowListOptionOnScreenOnly | Q.kCGWindowListExcludeDesktopElements
    for window in Q.CGWindowListCopyWindowInfo(options, Q.kCGNullWindowID):
        box = window["kCGWindowBounds"]
        found.append((window.get("kCGWindowOwnerName"), window.get("kCGWindowName"), int(box["X"]), int(box["Y"]), int(box["Width"]), int(box["Height"])))
    return found


def main():
    reaper, pictures = sys.argv[1:3]
    os.makedirs(pictures, exist_ok=True)
    data = os.path.expanduser("~/Library/Application Support/Fossy Dancer")
    os.makedirs(data, exist_ok=True)
    for name, text in {"guide.json": '{"seen": true}', "updates.json": '{"enabled": false}'}.items():
        with open(os.path.join(data, name), "w") as file:
            file.write(text)
    config = os.path.abspath("reaper-config")
    os.makedirs(os.path.join(config, "Scripts"), exist_ok=True)
    with open(os.path.join(config, "reaper.ini"), "w") as file:
        file.write("[reaper]\nverchk=0\n")
    shutil.copy(os.path.join(here, "try-daw.lua"), os.path.join(config, "Scripts", "__startup.lua"))
    log = open(os.path.join(pictures, "reaper.log"), "w")
    daw = subprocess.Popen([reaper, "-nosplash", "-newinst", "-cfgfile", os.path.join(config, "reaper.ini")], stdout=log, stderr=subprocess.STDOUT)
    shot = lambda name: desk.picture(os.path.join(pictures, name + ".png"))

    def tell(what):
        with open(os.path.join(config, what), "w"):
            pass

    def said():
        with open(os.path.join(config, "try.log"), errors="replace") as file:
            return file.read().split("\n")[-2]

    def answer():
        """Says no to REAPER's questions. True once its plugin window is there."""
        for window in all_windows():
            if window[0] == "SecurityAgent":
                # REAPER would like an administrator's password. It has to do without.
                desk.click(window[2] + 71, window[3] + window[5] - 30)
            elif window[0] == "REAPER" and window[4] == 260 and window[5] == 267:
                desk.click(window[2] + 70, window[3] + 236)
            elif "Fossy" in (window[1] or ""):
                return window
        return None

    try:
        plugin = desk.wait_for(answer, 90)
        # The notice's "Still Evaluating" button can be pressed after a few seconds.
        time.sleep(12)
        for window in all_windows():
            if (window[1] or "").startswith("About REAPER"):
                desk.click(window[2] + 437, window[3] + 382)
        time.sleep(1)
        shot("01-plugin")
        for window in all_windows():
            print("   ", window, flush=True)
        plugin = answer()
        if not plugin:
            return
        x, y = plugin[2] + (plugin[4] - 440) // 2, plugin[3] + plugin[5] - 600
        # The first click only brings the window to the front.
        desk.click(x + 30, y + 580)
        tell("play")
        time.sleep(11)
        shot("02-wheels")
        stage = (x + 68, y + 504)
        stage_below = (x + 218, y + 585)
        drag(*stage, stage[0] + 80, stage[1] - 60)
        shot("03-left")
        drag(*stage, stage[0] - 50, stage[1] - 90, "right")
        shot("04-right")
        drag(*stage, stage[0] + 70, stage[1] - 60, "middle")
        shot("05-middle")
        for name in BUTTONS:
            double(*stage, name)
        shot("06-reset")
        drag(*stage, stage[0] + 70, stage[1] - 60, "right", shift=True)
        shot("07-shift-right")
        double(*stage, "middle")

        desk.move(*stage)
        before = said()
        key(49)
        time.sleep(1.5)
        print(f"Space over the stage: {before} -> {said()}", flush=True)
        shot("08-space")
        # S splits, M sets a marker and R records in REAPER; Space plays.
        field = (x + 145, y + 260)
        desk.click(x + 45, y + 51)
        time.sleep(1)
        desk.click(*field)
        write("smart stage 1")
        print("typed:", said(), flush=True)
        shot("09a-typed")
        desk.move(x - 60, y + 300)
        write(" 2")
        key(12, ALT)
        key(51)
        key(12, ALT)
        time.sleep(0.5)
        shot("09b-typed-with-the-mouse-outside")
        subprocess.run(["pbcopy"], input=b"https://example.org/stage.glb")
        key(0, CMD)
        key(9, CMD)
        time.sleep(0.8)
        print("pasted:", said(), flush=True)
        shot("10a-pasted")
        key(0, CMD)
        key(7, CMD)
        write("cat ")
        key(9, CMD)
        time.sleep(0.5)
        shot("10b-cut-typed-pasted")
        key(53)
        time.sleep(0.5)
        for turn in range(2):
            key(49)
            time.sleep(1)
            print("Esc, Space:", said(), flush=True)
        desk.click(*field)
        write("3")
        desk.click(*stage_below)
        for turn in range(2):
            key(49)
            time.sleep(1)
            print("a click on the stage, Space:", said(), flush=True)
        # REAPER's main window, then straight back into the field.
        main_window = next(w for w in all_windows() if "EVALUATION" in (w[1] or ""))
        desk.click(main_window[2] + main_window[4] - 200, main_window[3] + 330)
        for turn in range(2):
            key(49)
            time.sleep(1)
            print("REAPER's window, Space:", said(), flush=True)
        desk.click(*field)
        write("4")
        shot("10c-one-click-from-the-main-window")
        desk.click(*field)
        write("4 a")
        print("back in the field:", said(), flush=True)
        shot("10d-another-click")
        tell("reopen")
        time.sleep(3)
        for turn in range(2):
            key(49)
            time.sleep(1)
            print("closed and opened while typing, Space:", said(), flush=True)
        shot("10e-reopened-while-typing")
        desk.click(x + 45, y + 51)
        time.sleep(1)
        desk.click(x + 45, y + 580)
        desk.click(x + 33, y + 399)
        print("the dancer:", desk.wait_for(desk.dancer, 20), flush=True)
        time.sleep(3)
        dancer = desk.dancer()
        if dancer:
            desk.click(dancer[0] + desk.CHEST[0], dancer[1] + desk.CHEST[1], "right")
            time.sleep(1.5)
        shot("11-dancer-menu")
        desk.click(x + 400, y + 590)
        for number in range(5):
            tell("reopen")
            time.sleep(3)
        shot("12-reopened")
        print("REAPER", daw.poll(), flush=True)
    finally:
        path = os.path.join(config, "try.log")
        if os.path.exists(path):
            with open(path, errors="replace") as file:
                print("--- try.log\n" + file.read())
        daw.kill()
        print("the dancer goes with REAPER:", bool(desk.wait_for(lambda: desk.dancer() is None, 8)))
    # The app by itself.
    for languages in (["tr-TR", "en-US"], ["de-DE", "en-US"]):
        subprocess.run(["defaults", "write", "-g", "AppleLanguages", "-array", *languages], check=True)
        app = subprocess.Popen(["/Applications/Fossy Dancer.app/Contents/MacOS/Fossy Dancer", "--backend", "dummy"], stdout=log, stderr=subprocess.STDOUT)
        desk.wait_for(desk.editor, 30)
        time.sleep(3)
        window = desk.editor()
        if window:
            desk.click(window[0] + 30, window[1] + 580)
            desk.click(window[0] + desk.SETTINGS[0], window[1] + desk.SETTINGS[1])
            time.sleep(1)
            desk.click(window[0] + desk.SETTINGS[0] + 100, window[1] + desk.SETTINGS[1] + 209)
            write("a b ")
            key(9, CMD)
            desk.move(window[0] + 700, window[1] + 300)
            write(" c")
        shot("13-app-" + languages[0])
        app.terminate()
        app.wait()


main()

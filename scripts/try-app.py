"""Uses the standalone app the way a person would, on a real Windows or macOS desktop, and takes
pictures: the window opens, the desktop dancer can be dragged, clicks beside it reach what is
below, it leaves the keyboard alone, its menu puts it on a podium under spotlights, the mouse wheel
resizes it, it hides and comes back, and it closes along with the app.

    python scripts/try-app.py path/to/fossy_dancer pictures [--model Some.vrm] [--expect-failure]

It moves the mouse, so do not touch it meanwhile. The app gets an empty data folder of its own;
yours is left alone. Needs Pillow, and on Windows uiautomation. On macOS it needs
pyobjc-framework-Quartz, and "Click wallpaper to reveal desktop" set to "Only in Stage Manager" in
the system settings. The workflow .github/workflows/try.yml runs it on GitHub's machines.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

from PIL import Image

MAC = sys.platform == "darwin"
TITLE = "Fossy Dancer"
DANCER_SIZE = (300, 400)
# The dancer's chest in its window, solid on the stick figure and on models, and an empty corner.
CHEST = (150, 155)
EMPTY = (20, 60)
# Where its window shows the menu opened on the chest, the podium, and a beam of light.
MENU = (152, 157, 255, 320)
PODIUM = (46, 300, 256, 366)
BEAM = (10, 100, 115, 250)
# The list of dancers in the app's window, and its first model once it is open.
DANCERS = (83, 17)
FIRST_DANCER = (55, 62)
# The app's settings, and what shows the desktop dancer once they are open.
SETTINGS = (48, 38)
SHOW_ON_DESKTOP = (33, 386)

if MAC:
    import Quartz

    MAC_EVENTS = {
        ("left", "down"): Quartz.kCGEventLeftMouseDown,
        ("left", "up"): Quartz.kCGEventLeftMouseUp,
        ("right", "down"): Quartz.kCGEventRightMouseDown,
        ("right", "up"): Quartz.kCGEventRightMouseUp,
    }
    held = None

    def post(kind, x, y, button):
        code = Quartz.kCGMouseButtonRight if button == "right" else Quartz.kCGMouseButtonLeft
        Quartz.CGEventPost(Quartz.kCGHIDEventTap, Quartz.CGEventCreateMouseEvent(None, kind, (x, y), code))

    def move(x, y):
        global position
        position = (x, y)
        post(Quartz.kCGEventLeftMouseDragged if held == "left" else Quartz.kCGEventMouseMoved, x, y, held or "left")

    def press(button, how):
        global held
        held = button if how == "down" else None
        post(MAC_EVENTS[(button, how)], *position, button)

    def scroll(steps):
        Quartz.CGEventPost(Quartz.kCGHIDEventTap, Quartz.CGEventCreateScrollWheelEvent(None, Quartz.kCGScrollEventUnitLine, 1, steps))

    def windows(owner="fossy"):
        """The app's windows, frontmost first: (x, y, width, height, process)."""
        found = []
        options = Quartz.kCGWindowListOptionOnScreenOnly | Quartz.kCGWindowListExcludeDesktopElements
        for window in Quartz.CGWindowListCopyWindowInfo(options, Quartz.kCGNullWindowID):
            if owner in window.get("kCGWindowOwnerName", "").lower():
                box = window["kCGWindowBounds"]
                found.append((int(box["X"]), int(box["Y"]), int(box["Width"]), int(box["Height"]), window["kCGWindowOwnerPID"]))
        return found

    def message():
        """Where the OK button is of a message the system shows for the app or the plugin, or None."""
        return next(((x + width // 2, y + height - 30) for x, y, width, height, _ in windows("usernotificationcenter")), None)

    def front():
        """The process that has the keyboard."""
        ask = lambda *words: subprocess.run(["lsappinfo", *words], capture_output=True, text=True).stdout.strip()
        found = re.search(r"\d+", ask("info", "-only", "pid", ask("front")))
        return found and int(found[0])

    def screen_height():
        return int(Quartz.CGDisplayBounds(Quartz.CGMainDisplayID()).size.height)

    def picture(path):
        subprocess.run(["screencapture", "-m", "-x", path], check=False)

    # The title bar above the window's content.
    TITLE_BAR = 28
else:
    import ctypes
    from ctypes import wintypes

    user32 = ctypes.windll.user32
    user32.GetForegroundWindow.restype = wintypes.HWND
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
    FLAGS = {("left", "down"): 0x2, ("left", "up"): 0x4, ("right", "down"): 0x8, ("right", "up"): 0x10}

    def move(x, y):
        user32.SetCursorPos(int(x), int(y))
        # A real move besides, so programs are told.
        user32.mouse_event(0x1, 0, 0, 0, 0)

    def press(button, how):
        user32.mouse_event(FLAGS[(button, how)], 0, 0, 0, 0)

    def scroll(steps):
        user32.mouse_event(0x800, 0, 0, 120 * steps, 0)

    def title_of(window):
        text = ctypes.create_unicode_buffer(200)
        user32.GetWindowTextW(window, text, 200)
        return text.value

    def windows():
        """The app's windows: (x, y, width, height, handle), by their content."""
        found = []

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def each(window, _):
            if user32.IsWindowVisible(window) and title_of(window) == TITLE:
                box, corner = wintypes.RECT(), wintypes.POINT(0, 0)
                user32.GetClientRect(window, ctypes.byref(box))
                user32.ClientToScreen(window, ctypes.byref(corner))
                found.append((corner.x, corner.y, box.right, box.bottom, window))
            return True

        user32.EnumWindows(each, 0)
        return found

    def front():
        """The window that has the keyboard."""
        return user32.GetForegroundWindow()

    def message():
        """Where the OK button is of a message the system shows for the app or the plugin, or None."""
        for x, y, width, height, window in windows():
            kind = ctypes.create_unicode_buffer(20)
            user32.GetClassNameW(window, kind, 20)
            if kind.value == "#32770":
                return x + width - 53, y + height - 22
        return None

    def screen_height():
        return user32.GetSystemMetrics(1)

    def taskbar():
        """What the taskbar says about the app, such as "Fossy Dancer - 1 running window"."""
        import uiautomation

        bar = uiautomation.PaneControl(searchDepth=1, ClassName="Shell_TrayWnd")
        return [control.Name for control, _ in uiautomation.WalkControl(bar) if "fossy" in control.Name.lower()]

    def picture(path):
        from PIL import ImageGrab

        ImageGrab.grab(include_layered_windows=True).save(path)

    TITLE_BAR = 0


def dancer():
    """The desktop dancer's window, told by its size, or None."""
    return next((w for w in windows() if abs(w[2] - DANCER_SIZE[0]) < 40 and abs(w[3] - DANCER_SIZE[1]) < 40), None)


def editor():
    """The app's own window, or None: where its content starts."""
    window = next((w for w in windows() if w[2] >= 430 and w[3] >= 590), None)
    return window and (window[0], window[1] + TITLE_BAR, *window[2:])


def gray(path, place, box, above):
    """How much of `box` in the window at `place` is gray and brighter than `above` in a picture,
    from 0 to 1. Around the stick figure, which is yellow, and in front of the app's dark stage,
    only the menu, the podium and the light are."""
    image = Image.open(path).convert("RGB")
    # High-resolution screens have several pixels to a point on macOS.
    scale = image.height / screen_height()
    x, y = place[0], place[1]
    part = image.crop([round(at * scale) for at in (x + box[0], y + box[1], x + box[2], y + box[3])]).tobytes()
    pixels = list(zip(part[0::3], part[1::3], part[2::3]))
    return sum(max(pixel) - min(pixel) < 30 and min(pixel) > above for pixel in pixels) / len(pixels)


def glide(x0, y0, x1, y1, seconds=0.6):
    steps = int(seconds * 60)
    for step in range(1, steps + 1):
        move(x0 + (x1 - x0) * step / steps, y0 + (y1 - y0) * step / steps)
        time.sleep(1 / 60)


def click(x, y, button="left"):
    move(x, y)
    time.sleep(0.25)
    press(button, "down")
    time.sleep(0.08)
    press(button, "up")
    time.sleep(0.5)


def drag(place, by):
    """Drags the dancer from `place`, and returns where it is then."""
    x, y = place[0], place[1]
    # Over the empty corner first: the window lets go of the mouse there and has to notice when
    # it comes back over the dancer.
    glide(x - 60, y - 60, x + EMPTY[0], y + EMPTY[1])
    time.sleep(0.4)
    glide(x + EMPTY[0], y + EMPTY[1], x + CHEST[0], y + CHEST[1])
    time.sleep(0.4)
    press("left", "down")
    time.sleep(0.2)
    glide(x + CHEST[0], y + CHEST[1], x + CHEST[0] + by[0], y + CHEST[1] + by[1], 1.0)
    time.sleep(0.3)
    press("left", "up")
    time.sleep(0.6)
    return dancer()


def close_messages():
    """Closes the messages macOS shows for the app or the plugin. Windows lets no program click on
    messages of its own."""
    for _ in range(10):
        button = wait_for(message, 2)
        if not button:
            return
        click(*button)


def wait_for(what, seconds):
    until = time.time() + seconds
    while time.time() < until:
        found = what()
        if found:
            return found
        time.sleep(0.25)
    return None


def main():
    options = argparse.ArgumentParser()
    options.add_argument("app")
    options.add_argument("pictures")
    options.add_argument("--model", help="a VRM model to choose in the app")
    options.add_argument("--expect-failure", action="store_true", help="the app cannot start here; see that it says so")
    options = options.parse_args()
    os.makedirs(options.pictures, exist_ok=True)

    def shot(name):
        path = os.path.join(options.pictures, name + ".png")
        picture(path)
        return path

    home = tempfile.mkdtemp(prefix="fossy-try-")
    data = os.path.join(home, "Library", "Application Support", "Fossy Dancer") if MAC else os.path.join(home, "Fossy Dancer")
    os.makedirs(os.path.join(data, "dancers"))
    for name, content in {"guide.json": {"seen": True}, "updates.json": {"enabled": False}}.items():
        with open(os.path.join(data, name), "w") as file:
            json.dump(content, file)
    if options.model:
        shutil.copy(options.model, os.path.join(data, "dancers"))
    environment = dict(os.environ, **({"HOME": home} if MAC else {"APPDATA": home}), RUST_BACKTRACE="1")

    problems = []

    def check(ok, what):
        print(("ok       " if ok else "PROBLEM  ") + what, flush=True)
        if not ok:
            problems.append(what)

    if MAC:
        # From an earlier trial, they would be in the way.
        close_messages()
    log = open(os.path.join(options.pictures, "app.log"), "w")
    # Without sound: on a Mac, the system would first ask about the microphone.
    silent = ["--backend", "dummy"] if MAC else []
    app = subprocess.Popen([os.path.abspath(options.app), *silent, "--desktop"], env=environment, stdout=log, stderr=subprocess.STDOUT)
    running = lambda: "it runs" if app.poll() is None else f"it quit with {app.returncode & 0xFFFFFFFF:#x}"
    try:
        if options.expect_failure:
            wait_for(lambda: app.poll() is not None, 20)
            check(app.poll() == 1, f"the app quits when it cannot start ({running()})")
            check(bool(wait_for(message, 10)), "a message says why")
            shot("failure")
        else:
            use(options, check, shot, running)
    finally:
        if app.poll() is None:
            app.terminate()
        gone = wait_for(lambda: dancer() is None, 8)
        check(bool(gone), "the desktop dancer closes with the app")
        log.close()
        with open(log.name, errors="replace") as file:
            print("--- the app's log ---\n" + file.read()[-6000:])
        shutil.rmtree(home, ignore_errors=True)
    print("all well" if not problems else f"{len(problems)} problems: {problems}")
    return 1 if problems else 0


def use(options, check, shot, running):
    window = wait_for(editor, 40)
    check(window is not None, f"the app's window opens ({running()})")
    place = wait_for(dancer, 40)
    time.sleep(3)
    shot("1-started")
    check(place is not None, f"the desktop dancer appears ({running()})")
    print("windows:", windows(), "in front:", front())
    if not place or not window:
        return
    check(front() != place[4], "it appears without taking the keyboard")
    if not MAC:
        style = user32.GetWindowLongW(place[4], -20)
        check(style & 0x08000080 == 0x08000080 and not style & 0x40000, f"it is no program window to Windows (style {style & 0xFFFFFFFF:#x})")
        print("the taskbar has", taskbar())

    moved = drag(place, (-180, -120))
    by = moved and (moved[0] - place[0], moved[1] - place[1])
    check(bool(by) and abs(by[0] + 180) <= 6 and abs(by[1] + 120) <= 6, f"dragging it 180 left and 120 up moves it by {by}")
    shot("2-dragged")
    place = moved or place

    # Put its empty corner over the app's list of dancers, and something else in front: a click on
    # the dancer has to stay with it, and one beside it on the app's stage, where nothing happens,
    # has to reach the app.
    dancers = (window[0] + DANCERS[0], window[1] + DANCERS[1])
    place = drag(place, (dancers[0] - EMPTY[0] - place[0], dancers[1] - EMPTY[1] - place[1])) or place
    shot("3-over-the-app")
    if front() == window[4]:
        # The wallpaper, at the bottom left.
        click(12, screen_height() - 100)
    before = front()
    chest = (place[0] + CHEST[0], place[1] + CHEST[1])
    click(*chest)
    after = front()
    check(before != window[4] and after == before, f"a click on it reaches nothing else and leaves the keyboard alone ({before}, then {after})")
    click(place[0] + 12, place[1] + 330)
    check(front() == window[4], f"a click beside it reaches the window below ({front()})")

    # Podium and Spotlights, below the mouse where the menu opened. Then beside the menu, which
    # closes it.
    click(*chest, "right")
    podium, spotlights = (chest[0] + 28, chest[1] + 79), (chest[0] + 28, chest[1] + 100)
    glide(*chest, *podium)
    time.sleep(0.6)
    seen = gray(shot("4-menu"), place, MENU, 120)
    check(seen > 0.02, f"a right-click on it opens its menu ({seen:.3f} of its place looks like one)")
    # Machines without a graphics card take a while to draw the first pictures of a podium. Clicks in
    # different places within one of them would count as one.
    for place_in_menu in (podium, spotlights, (chest[0] - 6, chest[1] + 4)):
        click(*place_in_menu)
        time.sleep(3)
    path = shot("5-podium")
    seen = gray(path, place, PODIUM, 90)
    check(seen > 0.1, f"the menu puts it on its podium ({seen:.3f} of its place looks like one)")
    seen = gray(path, place, BEAM, 45)
    check(seen > 0.2, f"the menu switches the spotlights on ({seen:.3f} of a beam's place is lit)")
    check(front() == window[4], f"the menu leaves the keyboard alone, too ({front()})")

    # A notch of the mouse wheel makes it smaller, and one the other way as big as before.
    move(chest[0], chest[1] + 10)
    time.sleep(1)
    sizes = []
    for steps in (-1, 1):
        scroll(steps)
        time.sleep(3)
        sizes.append((dancer() or (0, 0, 0, 0))[2:4])
    check(sizes == [(273, 364), DANCER_SIZE], f"the mouse wheel makes it smaller and bigger ({sizes})")

    # The last entry of its menu hides it, and the app's settings show it again.
    click(*chest, "right")
    time.sleep(2)
    click(chest[0] + 28, chest[1] + 152)
    check(bool(wait_for(lambda: dancer() is None, 8)), "the menu hides it")
    settings = (window[0] + SETTINGS[0], window[1] + SETTINGS[1])
    click(*settings)
    time.sleep(1)
    click(window[0] + SHOW_ON_DESKTOP[0], window[1] + SHOW_ON_DESKTOP[1])
    back = wait_for(dancer, 20)
    time.sleep(3)
    shot("6-back")
    check(bool(back) and back[:4] == place[:4], f"the app shows it again as it was ({back and back[:4]}, before {place[:4]})")
    click(*settings)

    if options.model:
        # The list, through a beam of light. This comes last, because machines without a graphics
        # card draw a 3D dancer too slowly to be used.
        click(*dancers)
        shot("7-dancers")
        click(window[0] + FIRST_DANCER[0], window[1] + FIRST_DANCER[1])
        time.sleep(15)
        shot("8-model")
    check(running() == "it runs", f"the app still runs ({running()})")


if __name__ == "__main__":
    sys.exit(main())

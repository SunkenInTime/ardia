"""usage: real_input.py --pid PID [--wait SECONDS] [--scale N] STEP...

Sends real mouse clicks and key presses to an app's window on a CI runner: a Mac
(scripts/dev/agent/run --ci --runner macos-26), Windows (--runner windows) or Linux
with X11 and a window manager. Steps run in order:

  click X,Y         left click
  right-click X,Y   right click
  key CHORD         such as mod+l, ctrl+shift+9 or escape
  wait SECONDS

X,Y counts from the window's top left corner, and a negative number from its right
or bottom edge: -120,-90 is near the bottom right. On Windows the numbers are
multiplied by the window's display scale; --scale sets another factor.

Keys are named by their place on a US keyboard, whatever layout is active. mod is
cmd on a Mac and ctrl elsewhere; cmd is the Windows key or Super elsewhere.

It first waits until the app's largest window holds still, and brings it to the
front. Before every press it checks that the app is still in front, and that the
pointer has arrived. It stops at the first miss with exit code 1 and lets go of
what it holds. Whether the app acted on the input is for the caller to check.

It refuses to run outside a CI runner, because it takes over the pointer and the
keyboard. On a Mac it needs pyobjc-framework-Quartz, on Linux xdotool.

In Python: import real_input; real_input.run(pid, ['key', 'mod+l'])."""

import argparse
import contextlib
import ctypes
import math
import os
import pathlib
import subprocess
import sys
import time

SMALLEST_WINDOW = 200
POLL_SECONDS = 0.25
EVENT_GAP_SECONDS = 0.04
POINTER_SECONDS = 2
MODIFIERS = {'ctrl', 'shift', 'alt', 'cmd'}
MAC_FLAGS = {'shift': 0x20000, 'ctrl': 0x40000, 'alt': 0x80000, 'cmd': 0x100000}
X11_KEYCODE_OFFSET = 8


def in_order(names, first):
    return {name: first + place for place, name in enumerate(names)}


EVDEV = {
    'escape': 1, **in_order('1234567890', 2), 'minus': 12, 'equal': 13, 'backspace': 14, 'tab': 15,
    **in_order('qwertyuiop', 16), 'bracketleft': 26, 'bracketright': 27, 'enter': 28, 'ctrl': 29,
    **in_order('asdfghjkl', 30), 'semicolon': 39, 'apostrophe': 40, 'grave': 41, 'shift': 42, 'backslash': 43,
    **in_order('zxcvbnm', 44), 'comma': 51, 'period': 52, 'slash': 53, 'alt': 56, 'space': 57,
    **in_order([f'f{n}' for n in range(1, 11)], 59), 'f11': 87, 'f12': 88,
    'home': 102, 'up': 103, 'pageup': 104, 'left': 105, 'right': 106, 'end': 107, 'down': 108, 'pagedown': 109,
    'delete': 111, 'cmd': 125,
}
WINDOWS_EXTENDED = {
    'home': 0x47, 'up': 0x48, 'pageup': 0x49, 'left': 0x4B, 'right': 0x4D, 'end': 0x4F, 'down': 0x50, 'pagedown': 0x51,
    'delete': 0x53, 'cmd': 0x5B,
}
MAC = {
    **in_order('asdfhgzxcv', 0), **in_order('bqweryt', 11), **in_order('123465', 18), 'equal': 24, '9': 25, '7': 26,
    'minus': 27, '8': 28, '0': 29, 'bracketright': 30, 'o': 31, 'u': 32, 'bracketleft': 33, 'i': 34, 'p': 35,
    'enter': 36, 'l': 37, 'j': 38, 'apostrophe': 39, 'k': 40, 'semicolon': 41, 'backslash': 42, 'comma': 43,
    'slash': 44, 'n': 45, 'm': 46, 'period': 47, 'tab': 48, 'space': 49, 'grave': 50, 'backspace': 51, 'escape': 53,
    'cmd': 55, 'shift': 56, 'alt': 58, 'ctrl': 59, 'f5': 96, 'f6': 97, 'f7': 98, 'f3': 99, 'f8': 100, 'f9': 101,
    'f11': 103, 'f10': 109, 'f12': 111, 'home': 115, 'pageup': 116, 'delete': 117, 'f4': 118, 'end': 119, 'f2': 120,
    'pagedown': 121, 'f1': 122, 'left': 123, 'right': 124, 'down': 125, 'up': 126,
}


class Miss(Exception):
    pass


def numbers(text, count):
    try:
        values = tuple(int(part) for part in text.split(','))
    except ValueError:
        values = ()
    if len(values) != count:
        raise ValueError(f'{text!r} is not {count} whole numbers with commas')
    return values


def key_names(chord, platform):
    names = ['cmd' if name == 'mod' and platform == 'macos' else 'ctrl' if name == 'mod' else name for name in chord.lower().split('+')]
    unknown = [name for name in names if name not in EVDEV]
    if unknown:
        raise ValueError(f'{chord!r} has no key called {unknown[0]!r}')
    if len(set(names)) != len(names) or not MODIFIERS.issuperset(names[:-1]):
        raise ValueError(f'{chord!r} is not a chord such as ctrl+shift+9 or escape')
    return names


def key_code(name, platform):
    if platform == 'macos':
        return {'code': MAC[name]}
    if platform == 'linux':
        return {'code': EVDEV[name] + X11_KEYCODE_OFFSET}
    extended = name in WINDOWS_EXTENDED
    return {'code': WINDOWS_EXTENDED[name] if extended else EVDEV[name], 'extended': extended}


def key_events(chord, platform):
    names, held, events = key_names(chord, platform), set(), []
    for down, order in ((True, names), (False, names[::-1])):
        for name in order:
            if name in MODIFIERS:
                (held.add if down else held.discard)(name)
            events.append({'do': 'key', 'down': down, 'held': sorted(held), **key_code(name, platform)})
    return events


def place(point, window, scale):
    left, top, right, bottom = window
    x, y = (min(-1, round(value * scale)) if value < 0 else round(value * scale) for value in point)
    at = (right + x if x < 0 else left + x, bottom + y if y < 0 else top + y)
    if not (left <= at[0] < right and top <= at[1] < bottom):
        raise Miss(f'{point[0]},{point[1]} is outside the window {left},{top},{right},{bottom}')
    return at


def parse_steps(words, platform):
    if not words or len(words) % 2:
        raise ValueError('steps come in pairs, such as: click 40,60 key mod+l wait 0.5')
    steps = list(zip(words[::2], words[1::2]))
    for kind, value in steps:
        if kind in ('click', 'right-click'):
            numbers(value, 2)
        elif kind == 'key':
            key_names(value, platform)
        elif kind != 'wait' or not 0 <= float(value) <= 60:
            raise ValueError(f'{kind} {value} is not a step')
    return steps


def step_events(step, platform, window, scale):
    kind, value = step
    if kind == 'wait':
        return [{'do': 'wait', 'seconds': float(value)}]
    if kind == 'key':
        return key_events(value, platform)
    x, y = place(numbers(value, 2), window, scale)
    button = 'right' if kind == 'right-click' else 'left'
    return [{'do': 'move', 'x': x, 'y': y}, *({'do': 'button', 'button': button, 'down': down, 'x': x, 'y': y} for down in (True, False))]


class MacScreen:
    def __init__(self):
        try:
            import AppKit
            import Quartz
        except ImportError:
            raise Miss('pyobjc is missing; run this in a venv after: pip install pyobjc-framework-Quartz') from None
        self.appkit, self.quartz = AppKit, Quartz
        if not Quartz.CGPreflightPostEventAccess():
            raise Miss('macOS lets this process send no input; use --runner macos-26')

    def windows(self, pid):
        on_screen = self.quartz.CGWindowListCopyWindowInfo(self.quartz.kCGWindowListOptionOnScreenOnly, 0) or []
        bounds = [w['kCGWindowBounds'] for w in on_screen if w['kCGWindowOwnerPID'] == pid and w['kCGWindowLayer'] == 0]
        return [(None, tuple(int(n) for n in (b['X'], b['Y'], b['X'] + b['Width'], b['Y'] + b['Height']))) for b in bounds]

    def front_pid(self):
        front = output('lsappinfo', 'front')
        pid = output('lsappinfo', 'info', '-only', 'pid', front).rpartition('=')[2]
        return int(pid) if pid.isdigit() else None

    def bring_to_front(self, pid, _):
        app = self.appkit.NSRunningApplication.runningApplicationWithProcessIdentifier_(pid)
        if app:
            app.activateWithOptions_(self.appkit.NSApplicationActivateAllWindows | self.appkit.NSApplicationActivateIgnoringOtherApps)

    def scale(self, _):
        return 1

    def pointer(self):
        at = self.quartz.CGEventGetLocation(self.quartz.CGEventCreate(None))
        return round(at.x), round(at.y)

    def post(self, event):
        q = self.quartz
        if event['do'] == 'key':
            made = q.CGEventCreateKeyboardEvent(None, event['code'], event['down'])
            of_the_key = q.CGEventGetFlags(made) & (q.kCGEventFlagMaskNumericPad | q.kCGEventFlagMaskSecondaryFn)
            q.CGEventSetFlags(made, of_the_key | sum(MAC_FLAGS[name] for name in event['held']))
        else:
            right = event.get('button') == 'right'
            kind = q.kCGEventMouseMoved if event['do'] == 'move' else {
                (False, True): q.kCGEventLeftMouseDown, (False, False): q.kCGEventLeftMouseUp,
                (True, True): q.kCGEventRightMouseDown, (True, False): q.kCGEventRightMouseUp,
            }[right, event['down']]
            made = q.CGEventCreateMouseEvent(None, kind, (event['x'], event['y']), q.kCGMouseButtonRight if right else q.kCGMouseButtonLeft)
        q.CGEventPost(q.kCGHIDEventTap, made)


class WindowsScreen:
    def __init__(self):
        from ctypes import wintypes
        self.types, self.user = wintypes, ctypes.WinDLL('user32', use_last_error=True)
        per_monitor = ctypes.c_void_p(-4)
        self.user.SetThreadDpiAwarenessContext.restype = ctypes.c_void_p
        if not self.user.SetThreadDpiAwarenessContext(per_monitor):
            raise Miss('Windows gives no positions in real pixels: this needs Windows 10 or Server 2016 or newer')
        self.user.GetForegroundWindow.restype = wintypes.HWND
        for name, more in (('GetWindowThreadProcessId', 1), ('GetWindowRect', 1), ('IsWindowVisible', 0), ('SetForegroundWindow', 0), ('GetDpiForWindow', 0)):
            getattr(self.user, name).argtypes = [wintypes.HWND] + [ctypes.c_void_p] * more

        class Mouse(ctypes.Structure):
            _fields_ = [('dx', wintypes.LONG), ('dy', wintypes.LONG), ('data', wintypes.DWORD), ('flags', wintypes.DWORD), ('time', wintypes.DWORD), ('extra', ctypes.c_size_t)]

        class Key(ctypes.Structure):
            _fields_ = [('vk', wintypes.WORD), ('scan', wintypes.WORD), ('flags', wintypes.DWORD), ('time', wintypes.DWORD), ('extra', ctypes.c_size_t)]

        class Either(ctypes.Union):
            _fields_ = [('mouse', Mouse), ('key', Key)]

        class Input(ctypes.Structure):
            _fields_ = [('type', wintypes.DWORD), ('either', Either)]

        self.Mouse, self.Key, self.Either, self.Input = Mouse, Key, Either, Input

    def owner(self, window):
        pid = self.types.DWORD()
        self.user.GetWindowThreadProcessId(window, ctypes.byref(pid))
        return pid.value

    def windows(self, pid):
        found = []

        @ctypes.WINFUNCTYPE(self.types.BOOL, self.types.HWND, self.types.LPARAM)
        def each(window, _):
            if self.owner(window) == pid and self.user.IsWindowVisible(window):
                rect = self.types.RECT()
                self.user.GetWindowRect(window, ctypes.byref(rect))
                found.append((window, (rect.left, rect.top, rect.right, rect.bottom)))
            return True

        self.user.EnumWindows(each, 0)
        return found

    def front_pid(self):
        window = self.user.GetForegroundWindow()
        return self.owner(window) if window else None

    def bring_to_front(self, _, window):
        self.send(self.Input(0, self.Either(mouse=self.Mouse(0, 0, 0, 0, 0, 0))))
        self.user.SetForegroundWindow(window)

    def send(self, made):
        if self.user.SendInput(1, ctypes.byref(made), ctypes.sizeof(made)) != 1:
            raise Miss(f'Windows refused the input: error {ctypes.get_last_error()}')

    def scale(self, window):
        return self.user.GetDpiForWindow(window) / 96

    def pointer(self):
        at = self.types.POINT()
        self.user.GetCursorPos(ctypes.byref(at))
        return at.x, at.y

    def post(self, event):
        if event['do'] == 'move':
            self.user.SetCursorPos(event['x'], event['y'])
            return
        if event['do'] == 'key':
            by_scan_code, released = 8, 2
            flags = by_scan_code | int(event['extended']) | (0 if event['down'] else released)
            made = self.Input(1, self.Either(key=self.Key(0, event['code'], flags, 0, 0)))
        else:
            pressed = 8 if event['button'] == 'right' else 2
            made = self.Input(0, self.Either(mouse=self.Mouse(0, 0, 0, pressed if event['down'] else pressed * 2, 0, 0)))
        self.send(made)


class X11Screen:
    def __init__(self):
        sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / 'build/linux'))
        import x11_click
        self.x11 = x11_click
        if not output('xdotool', 'getmouselocation'):
            raise Miss('xdotool reaches no X display; set DISPLAY')

    def numbers(self, command, *words):
        rows = dict(line.split('=', 1) for line in output('xdotool', command, '--shell', *words).splitlines() if '=' in line)
        return {name: int(value) for name, value in rows.items() if value.lstrip('-').isdigit()}

    def windows(self, pid):
        found = []
        for window in output('xdotool', 'search', '--onlyvisible', '--pid', pid).split():
            at = self.numbers('getwindowgeometry', window)
            if at.keys() >= {'X', 'Y', 'WIDTH', 'HEIGHT'}:
                found.append((window, (at['X'], at['Y'], at['X'] + at['WIDTH'], at['Y'] + at['HEIGHT'])))
        return found

    def front_pid(self):
        pid = output('xdotool', 'getactivewindow', 'getwindowpid')
        return int(pid) if pid.isdigit() else None

    def bring_to_front(self, _, window):
        output('xdotool', 'windowactivate', window)

    def scale(self, _):
        return 1

    def pointer(self):
        at = self.numbers('getmouselocation')
        return at.get('X'), at.get('Y')

    def post(self, event):
        def fake(xlib, xtst, display):
            if event['do'] == 'move':
                xtst.XTestFakeMotionEvent(display, xlib.XDefaultScreen(display), event['x'], event['y'], 0)
            elif event['do'] == 'button':
                xtst.XTestFakeButtonEvent(display, 3 if event['button'] == 'right' else 1, event['down'], 0)
            else:
                xtst.XTestFakeKeyEvent(display, event['code'], event['down'], 0)

        try:
            self.x11.send(os.environ.get('DISPLAY', ''), fake)
        except RuntimeError as error:
            raise Miss(str(error)) from None


PLATFORMS = {'darwin': ('macos', MacScreen), 'win32': ('windows', WindowsScreen), 'linux': ('linux', X11Screen)}


def output(*words):
    try:
        return subprocess.run([str(word) for word in words], capture_output=True, text=True, timeout=10).stdout.strip()
    except (OSError, subprocess.TimeoutExpired) as error:
        raise Miss(f'{words[0]} gave no answer: {error}') from None


def until(answer, seconds, problem, clock, sleep):
    deadline = clock() + seconds
    while True:
        found = answer()
        if found is not None:
            return found
        if clock() >= deadline:
            raise Miss(problem)
        sleep(POLL_SECONDS)


class Hand:
    def __init__(self, screen, platform, pid, wait=30, scale=None, clock=time.monotonic, sleep=time.sleep):
        self.screen, self.platform, self.pid, self.scale = screen, platform, pid, scale
        self.wait, self.clock, self.sleep = wait, clock, sleep

    def until(self, answer, seconds, problem):
        return until(answer, seconds, problem, self.clock, self.sleep)

    def largest_window(self):
        big = [(window, rect) for window, rect in self.screen.windows(self.pid) if min(rect[2] - rect[0], rect[3] - rect[1]) >= SMALLEST_WINDOW]
        return max(big, key=lambda each: (each[1][2] - each[1][0]) * (each[1][3] - each[1][1]), default=None)

    def still_window(self):
        before = [None]

        def same_twice():
            now, last = self.largest_window(), before[0]
            before[0] = now
            return now if now == last else None

        return self.until(same_twice, self.wait, f'process {self.pid} has no window that holds still')

    def in_front(self):
        return True if self.screen.front_pid() == self.pid else None

    def take_front(self):
        window, _ = self.still_window()

        def ask():
            if self.in_front():
                return True
            self.screen.bring_to_front(self.pid, window)
            return None

        hint = '; is a window manager such as openbox running?' if self.platform == 'linux' else ''
        self.until(ask, self.wait, f"process {self.pid} doesn't come to the front{hint}")

    def check_front(self, step):
        front = self.screen.front_pid()
        if front != self.pid:
            raise Miss(f'{" ".join(step)}: process {front or "unknown"} is in front, not {self.pid}')

    def do(self, step):
        if step[0] == 'wait':
            self.sleep(float(step[1]))
            return
        window, rect = self.still_window()
        self.check_front(step)
        pressed = []
        try:
            for event in step_events(step, self.platform, rect, self.scale or self.screen.scale(window)):
                if event.get('down'):
                    self.check_front(step)
                    pressed.append(event)
                self.screen.post(event)
                if event.get('down') is False:
                    pressed.pop()
                self.sleep(EVENT_GAP_SECONDS)
                if event['do'] == 'move':
                    self.pointer_at((event['x'], event['y']))
        finally:
            for event in reversed(pressed):
                with contextlib.suppress(Miss):
                    self.screen.post({**event, 'down': False, 'held': []})

    def pointer_at(self, aim):
        self.until(lambda: True if self.screen.pointer() == aim else None, POINTER_SECONDS, f'the pointer never got to {aim[0]},{aim[1]}')


def run(pid, words, wait=30, scale=None):
    if os.environ.get('GITHUB_ACTIONS') != 'true':
        raise Miss('this takes over the pointer and keyboard, so it runs only on a CI runner; see --help')
    if not 0 <= wait < math.inf or not (scale is None or 0 < scale < math.inf):
        raise ValueError(f'--wait {wait} and --scale {scale} have to be numbers of 0 or more, and a scale above 0')
    platform, screen = PLATFORMS[sys.platform]
    steps = parse_steps(words, platform)
    hand = Hand(screen(), platform, pid, wait, scale)
    hand.take_front()
    for step in steps:
        hand.do(step)


def main(argv=None):
    parser = argparse.ArgumentParser(usage=argparse.SUPPRESS, description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--pid', type=int, required=True, help="the app's process")
    parser.add_argument('--wait', type=float, default=30, help='seconds to wait for its window (30)')
    parser.add_argument('--scale', type=float, help='multiplies every X,Y')
    parser.add_argument('steps', nargs=argparse.REMAINDER, metavar='STEP')
    args = parser.parse_args(argv)
    try:
        run(args.pid, args.steps, args.wait, args.scale)
    except ValueError as error:
        parser.error(str(error))
    except Miss as error:
        print(f'real_input.py: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())

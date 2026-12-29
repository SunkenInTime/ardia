#!/usr/bin/env python3
"""usage: x11_windows.py --display DISPLAY

Prints the windows an X display shows as a JSON list, bottom one first: each one's id, name, place and size on the screen,
borders included, and whether it is a menu or tooltip that places itself. film-flow uses it to refuse a film that would cut
off a window."""

import argparse
import ctypes
import json
import sys

INPUT_OUTPUT = 1
VIEWABLE = 2


class Attributes(ctypes.Structure):
    _fields_ = [
        ('x', ctypes.c_int), ('y', ctypes.c_int), ('width', ctypes.c_int), ('height', ctypes.c_int),
        ('border_width', ctypes.c_int), ('depth', ctypes.c_int), ('visual', ctypes.c_void_p), ('root', ctypes.c_ulong),
        ('window_class', ctypes.c_int), ('bit_gravity', ctypes.c_int), ('win_gravity', ctypes.c_int),
        ('backing_store', ctypes.c_int), ('backing_planes', ctypes.c_ulong), ('backing_pixel', ctypes.c_ulong),
        ('save_under', ctypes.c_int), ('colormap', ctypes.c_ulong), ('map_installed', ctypes.c_int),
        ('map_state', ctypes.c_int), ('all_event_masks', ctypes.c_long), ('your_event_mask', ctypes.c_long),
        ('do_not_propagate_mask', ctypes.c_long), ('override_redirect', ctypes.c_int), ('screen', ctypes.c_void_p),
    ]


def shown(window, name, found):
    if found.map_state != VIEWABLE or found.window_class != INPUT_OUTPUT:
        return None
    border = 2 * found.border_width
    return {
        'id': hex(window), 'name': name, 'x': found.x, 'y': found.y,
        'width': found.width + border, 'height': found.height + border, 'placesItself': bool(found.override_redirect),
    }


def windows(display_name):
    xlib = ctypes.CDLL('libX11.so.6')
    window = ctypes.c_ulong
    ignored = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)(lambda _display, _error: 0)
    xlib.XSetErrorHandler.argtypes = [ctypes.c_void_p]
    xlib.XSetErrorHandler(ctypes.cast(ignored, ctypes.c_void_p))
    xlib.XOpenDisplay.restype = ctypes.c_void_p
    xlib.XOpenDisplay.argtypes = [ctypes.c_char_p]
    xlib.XDefaultRootWindow.restype = window
    xlib.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    xlib.XQueryTree.argtypes = [
        ctypes.c_void_p, window, ctypes.POINTER(window), ctypes.POINTER(window),
        ctypes.POINTER(ctypes.POINTER(window)), ctypes.POINTER(ctypes.c_uint),
    ]
    xlib.XGetWindowAttributes.argtypes = [ctypes.c_void_p, window, ctypes.POINTER(Attributes)]
    xlib.XFetchName.argtypes = [ctypes.c_void_p, window, ctypes.POINTER(ctypes.c_char_p)]
    xlib.XCloseDisplay.argtypes = [ctypes.c_void_p]
    display = xlib.XOpenDisplay(display_name.encode())
    if not display:
        raise RuntimeError(f'can not open X display {display_name}')
    try:
        root, parent, children, count = window(), window(), ctypes.POINTER(window)(), ctypes.c_uint()
        if not xlib.XQueryTree(
            display, xlib.XDefaultRootWindow(display), ctypes.byref(root), ctypes.byref(parent),
            ctypes.byref(children), ctypes.byref(count),
        ):
            raise RuntimeError(f'can not list the windows of {display_name}')
        listed = []
        for child in children[:count.value]:
            found, name = Attributes(), ctypes.c_char_p()
            if not xlib.XGetWindowAttributes(display, child, ctypes.byref(found)):
                continue
            xlib.XFetchName(display, child, ctypes.byref(name))
            listed.append(shown(child, (name.value or b'').decode('utf-8', 'replace'), found))
        return [each for each in listed if each]
    finally:
        xlib.XCloseDisplay(display)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--display', required=True)
    args = parser.parse_args(argv)
    try:
        print(json.dumps(windows(args.display)))
    except (OSError, RuntimeError) as error:
        print(f'x11_windows.py: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())

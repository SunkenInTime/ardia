"""usage: x11-windows.py WINDOW...

Prints JSON for each X11 window id that still exists on DISPLAY: the windows it lies in, up to the root, and whether
no window manager looks after it (override-redirect). A window that is there but can't be followed up to the root, not
even on a second look, is null. Core Browser Vitals uses it to count browser windows, because
xdotool can't tell a window from the page inside it."""

import ctypes
import ctypes.util
import json
import sys


GONE = 'gone'


class Attributes(ctypes.Structure):
    _fields_ = [
        *((name, ctypes.c_int) for name in ('x', 'y', 'width', 'height', 'border_width', 'depth')),
        ('visual', ctypes.c_void_p), ('root', ctypes.c_ulong),
        *((name, ctypes.c_int) for name in ('kind', 'bit_gravity', 'win_gravity', 'backing_store')),
        ('backing_planes', ctypes.c_ulong), ('backing_pixel', ctypes.c_ulong), ('save_under', ctypes.c_int),
        ('colormap', ctypes.c_ulong), ('map_installed', ctypes.c_int), ('map_state', ctypes.c_int),
        *((name, ctypes.c_long) for name in ('all_event_masks', 'your_event_mask', 'do_not_propagate_mask')),
        ('override_redirect', ctypes.c_int), ('screen', ctypes.c_void_p),
    ]


def main(windows):
    path = ctypes.util.find_library('X11')
    if not path:
        sys.exit('libX11 is not installed')
    x = ctypes.CDLL(path)
    x.XOpenDisplay.restype = ctypes.c_void_p
    x.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x.XGetWindowAttributes.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(Attributes)]
    x.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong, *[ctypes.POINTER(ctypes.c_ulong)] * 2,
                             ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_uint)]
    x.XFree.argtypes = [ctypes.c_void_p]
    gone = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)(lambda display, event: 0)
    x.XSetErrorHandler(gone)
    display = x.XOpenDisplay(None)
    if not display:
        sys.exit('can not open the X display')

    def parent(window):
        root, above, children, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_void_p(), ctypes.c_uint()
        if not x.XQueryTree(display, window, *map(ctypes.byref, (root, above, children, count))):
            return None
        if children.value:
            x.XFree(children)
        return above.value

    def look(window):
        attributes = Attributes()
        if not x.XGetWindowAttributes(display, window, ctypes.byref(attributes)):
            return GONE
        inside, above = [], parent(window)
        while above:
            inside.append(str(above))
            above = parent(above)
        return None if above is None else {'inside': inside, 'unmanaged': bool(attributes.override_redirect)}

    seen = {str(window): look(window) or look(window) for window in windows}
    print(json.dumps({window: said for window, said in seen.items() if said != GONE}))


if __name__ == '__main__':
    if len(sys.argv) < 2 or not all(word.isdigit() for word in sys.argv[1:]):
        sys.exit(__doc__)
    main([int(word) for word in sys.argv[1:]])

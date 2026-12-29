"""usage: screen_color.py --display DISPLAY --rgb R,G,B [--tolerance N] [--ppm FILE]

Reads the root window of an X display through libX11 and prints, as JSON, its
size and how many of its pixels are within N (default 6) of R,G,B on every
channel. The Linux smoke test uses it to prove a hosted page reached the
screen, not just that its tab finished loading. --ppm also writes the whole
root window to FILE as an 8-bit binary PPM, for checks that need to see where
something is drawn."""

import argparse
import array
import ctypes
import ctypes.util
import json
import pathlib
import sys

Z_PIXMAP = 2
LSB_FIRST = 0
ALL_PLANES = (1 << (8 * ctypes.sizeof(ctypes.c_ulong))) - 1


class XImage(ctypes.Structure):
    _fields_ = [
        ('width', ctypes.c_int),
        ('height', ctypes.c_int),
        ('xoffset', ctypes.c_int),
        ('format', ctypes.c_int),
        ('data', ctypes.POINTER(ctypes.c_ubyte)),
        ('byte_order', ctypes.c_int),
        ('bitmap_unit', ctypes.c_int),
        ('bitmap_bit_order', ctypes.c_int),
        ('bitmap_pad', ctypes.c_int),
        ('depth', ctypes.c_int),
        ('bytes_per_line', ctypes.c_int),
        ('bits_per_pixel', ctypes.c_int),
        ('red_mask', ctypes.c_ulong),
        ('green_mask', ctypes.c_ulong),
        ('blue_mask', ctypes.c_ulong),
    ]


def _channel(pixel, mask):
    if not mask:
        return 0
    shift = (mask & -mask).bit_length() - 1
    value = (pixel & mask) >> shift
    width = (mask >> shift).bit_length()
    return value if width == 8 else round(value * 255 / ((1 << width) - 1))


def _words(data, width, height, bytes_per_line, little_endian):
    if bytes_per_line < width * 4 or len(data) < bytes_per_line * height:
        raise ValueError(f'{len(data)} bytes can not hold {height} rows of {width} 32-bit pixels at {bytes_per_line} bytes a row')
    words = array.array('I')
    words.frombytes(bytes(data[:bytes_per_line * height]))
    if little_endian != (sys.byteorder == 'little'):
        words.byteswap()
    return words, bytes_per_line // 4


def count_matching(data, width, height, bytes_per_line, masks, rgb, tolerance, little_endian=True):
    words, stride = _words(data, width, height, bytes_per_line, little_endian)
    red_mask, green_mask, blue_mask = masks
    want_r, want_g, want_b = rgb
    seen = {}
    matched = 0
    for row in range(height):
        start = row * stride
        for pixel in words[start:start + width]:
            hit = seen.get(pixel)
            if hit is None:
                hit = (abs(_channel(pixel, red_mask) - want_r) <= tolerance and
                       abs(_channel(pixel, green_mask) - want_g) <= tolerance and
                       abs(_channel(pixel, blue_mask) - want_b) <= tolerance)
                seen[pixel] = hit
            matched += hit
    return matched


def to_ppm(data, width, height, bytes_per_line, masks, little_endian=True):
    words, stride = _words(data, width, height, bytes_per_line, little_endian)
    red_mask, green_mask, blue_mask = masks
    rgb = {pixel: bytes((_channel(pixel, red_mask), _channel(pixel, green_mask), _channel(pixel, blue_mask)))
           for pixel in set(words)}
    rows = (b''.join(map(rgb.__getitem__, words[row * stride:row * stride + width])) for row in range(height))
    return f'P6\n{width} {height}\n255\n'.encode() + b''.join(rows)


def parse_rgb(text):
    parts = text.split(',')
    if len(parts) != 3 or not all(part.strip().isdigit() for part in parts):
        raise argparse.ArgumentTypeError(f'{text!r} is not R,G,B')
    values = tuple(int(part) for part in parts)
    if any(value > 255 for value in values):
        raise argparse.ArgumentTypeError(f'{text!r} has a channel over 255')
    return values


def read_root(display_name):
    path = ctypes.util.find_library('X11')
    if not path:
        raise RuntimeError('libX11 is not installed')
    xlib = ctypes.CDLL(path)
    xlib.XOpenDisplay.restype = ctypes.c_void_p
    xlib.XOpenDisplay.argtypes = [ctypes.c_char_p]
    xlib.XDefaultScreen.argtypes = [ctypes.c_void_p]
    xlib.XRootWindow.restype = ctypes.c_ulong
    xlib.XRootWindow.argtypes = [ctypes.c_void_p, ctypes.c_int]
    xlib.XDisplayWidth.argtypes = [ctypes.c_void_p, ctypes.c_int]
    xlib.XDisplayHeight.argtypes = [ctypes.c_void_p, ctypes.c_int]
    xlib.XGetImage.restype = ctypes.POINTER(XImage)
    xlib.XGetImage.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int,
                               ctypes.c_uint, ctypes.c_uint, ctypes.c_ulong, ctypes.c_int]
    xlib.XCloseDisplay.argtypes = [ctypes.c_void_p]
    handler_type = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
    xlib.XSetErrorHandler.restype = handler_type
    xlib.XSetErrorHandler.argtypes = [handler_type]
    keep_handler = handler_type(lambda _display, _event: 0)
    xlib.XSetErrorHandler(keep_handler)
    display = xlib.XOpenDisplay(display_name.encode())
    if not display:
        raise RuntimeError(f'can not open X display {display_name}')
    try:
        screen = xlib.XDefaultScreen(display)
        width = xlib.XDisplayWidth(display, screen)
        height = xlib.XDisplayHeight(display, screen)
        image = xlib.XGetImage(display, xlib.XRootWindow(display, screen), 0, 0, width, height, ALL_PLANES, Z_PIXMAP)
        if not image:
            raise RuntimeError(f'XGetImage failed on {display_name}')
        found = image.contents
        if found.bits_per_pixel != 32:
            raise RuntimeError(f'{display_name} has {found.bits_per_pixel}-bit pixels; only 32-bit pixels are read')
        size = found.bytes_per_line * found.height
        data = ctypes.string_at(found.data, size)
        return {
            'data': data,
            'width': found.width,
            'height': found.height,
            'bytes_per_line': found.bytes_per_line,
            'masks': (found.red_mask, found.green_mask, found.blue_mask),
            'little_endian': found.byte_order == LSB_FIRST,
        }
    finally:
        xlib.XCloseDisplay(display)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--display', required=True)
    parser.add_argument('--rgb', required=True, type=parse_rgb)
    parser.add_argument('--tolerance', type=int, default=6)
    parser.add_argument('--ppm', type=pathlib.Path)
    args = parser.parse_args(argv)
    try:
        root = read_root(args.display)
    except RuntimeError as error:
        print(f'screen_color.py: {error}', file=sys.stderr)
        return 1
    matched = count_matching(root['data'], root['width'], root['height'], root['bytes_per_line'],
                             root['masks'], args.rgb, args.tolerance, root['little_endian'])
    if args.ppm:
        args.ppm.write_bytes(to_ppm(root['data'], root['width'], root['height'], root['bytes_per_line'],
                                    root['masks'], root['little_endian']))
    print(json.dumps({'width': root['width'], 'height': root['height'], 'matched': matched}))
    return 0


if __name__ == '__main__':
    sys.exit(main())

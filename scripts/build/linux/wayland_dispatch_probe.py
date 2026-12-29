"""usage: wayland_dispatch_probe.py LIBWAYLAND_CLIENT

Loads LIBWAYLAND_CLIENT, connects it to one end of a socket pair, gives a wl_registry a
wl_proxy dispatcher (as Rust's wayland-backend does for every proxy it creates), writes one
wl_registry.global event from the other end and dispatches it. Prints "dispatched 1" and exits 0
when the dispatcher ran. A library whose dispatcher call traps (CFI icall) dies by its signal.
"""
import ctypes
import os
import resource
import socket
import struct
import sys

GET_REGISTRY = 1
REGISTRY_ID = 2
GLOBAL = 0


def global_event(name, interface, version):
    text = interface.encode() + b'\0'
    padded = text + b'\0' * (-len(text) % 4)
    body = struct.pack('<II', name, len(text)) + padded + struct.pack('<I', version)
    return struct.pack('<II', REGISTRY_ID, (8 + len(body)) << 16 | GLOBAL) + body


def main(path):
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    library = ctypes.CDLL(path)
    client, server = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
    library.wl_display_connect_to_fd.restype = ctypes.c_void_p
    library.wl_display_connect_to_fd.argtypes = [ctypes.c_int]
    display = library.wl_display_connect_to_fd(os.dup(client.fileno()))
    if not display:
        print('wl_display_connect_to_fd failed', file=sys.stderr)
        return 2
    interface = ctypes.addressof(ctypes.c_char.in_dll(library, 'wl_registry_interface'))
    library.wl_proxy_marshal_flags.restype = ctypes.c_void_p
    registry = library.wl_proxy_marshal_flags(ctypes.c_void_p(display), ctypes.c_uint32(GET_REGISTRY),
                                              ctypes.c_void_p(interface), ctypes.c_uint32(1), ctypes.c_uint32(0),
                                              ctypes.c_void_p(None))
    if not registry:
        print('wl_display.get_registry failed', file=sys.stderr)
        return 2
    seen = []
    dispatcher_type = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32,
                                       ctypes.c_void_p, ctypes.c_void_p)
    dispatcher = dispatcher_type(lambda implementation, target, opcode, message, args: seen.append(opcode) or 0)
    library.wl_proxy_add_dispatcher.argtypes = [ctypes.c_void_p, dispatcher_type, ctypes.c_void_p, ctypes.c_void_p]
    if library.wl_proxy_add_dispatcher(ctypes.c_void_p(registry), dispatcher, None, None) != 0:
        print('wl_proxy_add_dispatcher failed', file=sys.stderr)
        return 2
    server.sendall(global_event(1, 'wl_compositor', 4))
    library.wl_display_dispatch.argtypes = [ctypes.c_void_p]
    if library.wl_display_dispatch(ctypes.c_void_p(display)) < 0:
        print('wl_display_dispatch failed', file=sys.stderr)
        return 2
    print(f'dispatched {len(seen)}')
    return 0 if seen == [GLOBAL] else 1


if __name__ == '__main__':
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        sys.exit(64)
    sys.exit(main(sys.argv[1]))

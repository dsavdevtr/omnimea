# Drive an X display with the XTest extension (no xdotool here): click, type, keys, screenshot.
# Usage: python3 -I xt.py <display> <command> [args...]
#   click X Y | type TEXT | key NAME [NAME...] (e.g. Return, Tab, ctrl+s) | shot FILE
#   close: ask every top-level window to close (WM_DELETE_WINDOW, as a window manager does)
import ctypes
import subprocess
import sys
import time

display_name = sys.argv[1]
x11 = ctypes.cdll.LoadLibrary('libX11.so.6')
xtst = ctypes.cdll.LoadLibrary('libXtst.so.6')
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x11.XStringToKeysym.restype = ctypes.c_ulong
x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
x11.XFlush.argtypes = [ctypes.c_void_p]
x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
xtst.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
xtst.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
xtst.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]

d = x11.XOpenDisplay(display_name.encode())
if not d:
    sys.exit(f'cannot open display {display_name}')

SHIFTED = {'~': 'asciitilde', '!': 'exclam', '@': 'at', '#': 'numbersign', '$': 'dollar', '%': 'percent',
           '^': 'asciicircum', '&': 'ampersand', '*': 'asterisk', '(': 'parenleft', ')': 'parenright',
           '_': 'underscore', '+': 'plus', '{': 'braceleft', '}': 'braceright', '|': 'bar', ':': 'colon',
           '"': 'quotedbl', '<': 'less', '>': 'greater', '?': 'question'}
PLAIN = {' ': 'space', '-': 'minus', '=': 'equal', '[': 'bracketleft', ']': 'bracketright', '\\': 'backslash',
         ';': 'semicolon', "'": 'apostrophe', ',': 'comma', '.': 'period', '/': 'slash', '`': 'grave',
         '\n': 'Return'}


def code(name):
    ks = x11.XStringToKeysym(name.encode())
    kc = x11.XKeysymToKeycode(d, ks)
    if not kc:
        sys.exit(f'no keycode for {name}')
    return kc


def press(names):
    codes = [code(n) for n in names]
    for c in codes:
        xtst.XTestFakeKeyEvent(d, c, 1, 0)
    for c in reversed(codes):
        xtst.XTestFakeKeyEvent(d, c, 0, 0)
    x11.XFlush(d)
    time.sleep(0.03)


def type_text(text):
    for ch in text:
        if ch.isalpha() and ch.isupper():
            press(['Shift_L', ch.lower()])
        elif ch.isalnum():
            press([ch])
        elif ch in SHIFTED:
            press(['Shift_L', SHIFTED[ch]])
        elif ch in PLAIN:
            press([PLAIN[ch]])
        else:
            sys.exit(f'cannot type {ch!r}')


cmd, args = sys.argv[2], sys.argv[3:]
if cmd == 'click':
    x, y = int(args[0]), int(args[1])
    xtst.XTestFakeMotionEvent(d, -1, x, y, 0)
    x11.XFlush(d)
    time.sleep(0.05)
    xtst.XTestFakeButtonEvent(d, 1, 1, 0)
    xtst.XTestFakeButtonEvent(d, 1, 0, 0)
    x11.XFlush(d)
elif cmd == 'type':
    type_text(' '.join(args))
elif cmd == 'key':
    for combo in args:
        press([{'ctrl': 'Control_L', 'shift': 'Shift_L', 'alt': 'Alt_L'}.get(p, p) for p in combo.split('+')])
elif cmd == 'close':
    # No window manager under Xvfb: send the ClientMessage one would send for the close button.
    class ClientMessage(ctypes.Structure):
        _fields_ = [('type', ctypes.c_int), ('serial', ctypes.c_ulong), ('send_event', ctypes.c_int),
                    ('display', ctypes.c_void_p), ('window', ctypes.c_ulong), ('message_type', ctypes.c_ulong),
                    ('format', ctypes.c_int), ('data', ctypes.c_long * 5), ('pad', ctypes.c_long * 12)]
    x11.XInternAtom.restype = ctypes.c_ulong
    x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    x11.XDefaultRootWindow.restype = ctypes.c_ulong
    x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    x11.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_ulong),
                               ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)), ctypes.POINTER(ctypes.c_uint)]
    x11.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.c_void_p]
    protocols, delete = x11.XInternAtom(d, b'WM_PROTOCOLS', 0), x11.XInternAtom(d, b'WM_DELETE_WINDOW', 0)
    root, parent, children, n = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
    x11.XQueryTree(d, x11.XDefaultRootWindow(d), ctypes.byref(root), ctypes.byref(parent), ctypes.byref(children), ctypes.byref(n))
    for i in range(n.value):
        ev = ClientMessage(type=33, send_event=1, display=d, window=children[i], message_type=protocols, format=32)
        ev.data[0], ev.data[1] = delete, 0
        x11.XSendEvent(d, children[i], 0, 0, ctypes.byref(ev))
    x11.XFlush(d)
elif cmd == 'shot':
    x11.XCloseDisplay(d)
    subprocess.run(['ffmpeg', '-loglevel', 'error', '-y', '-f', 'x11grab', '-video_size', '1440x900', '-i',
                    display_name, '-frames:v', '1', args[0]], check=True)
    sys.exit(0)
else:
    sys.exit(f'unknown command {cmd}')
x11.XCloseDisplay(d)

"""Stands in for a full-screen program such as Claude Code (with "tui": "fullscreen") in tests/mouse.mjs.

Turns on the terminal modes named on the command line, then prints every input it receives on its own line
as `IN <bytes>`, with ESC written as `ESC`, until it reads `q`.
  alt  the alternate screen (?1049)
  sgr  mouse reports for clicks, drags and motion in SGR encoding (?1000 ?1002 ?1003 ?1006), as Claude Code does
  x10  mouse reports for clicks in the original encoding (?1000)
"""
import os
import sys
import termios
import tty

MODES = {"alt": "\x1b[?1049h", "sgr": "\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h", "x10": "\x1b[?1000h"}

fd = sys.stdin.fileno()
saved = termios.tcgetattr(fd)
tty.setraw(fd)
out = sys.stdout
try:
    out.write("".join(MODES[m] for m in sys.argv[1:]) + "READY\r\n")
    out.flush()
    while True:
        data = os.read(fd, 1024)
        if not data or b"q" in data:
            break
        text = data.decode("latin-1").replace("\x1b", "ESC")
        out.write("IN " + "".join(c if " " <= c <= "~" else "\\x%02x" % ord(c) for c in text) + "\r\n")
        out.flush()
finally:
    out.write("\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1049l")
    out.flush()
    termios.tcsetattr(fd, termios.TCSADRAIN, saved)

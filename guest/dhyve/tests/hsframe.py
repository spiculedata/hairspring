"""Reference decoder for the guest's console output, used by the tests (the host side has its own).
Frames: "O <text>" / "E <text>" / "O+ <text>" / "E+ <text>"; escapes: \\\\ and \\xNN. Unframed lines start with HS_."""
import re

_ESC = re.compile(r"\\(?:\\|x[0-9a-fA-F]{2})")


def decode_text(text):
    out = bytearray()
    i = 0
    while i < len(text):
        c = text[i]
        if c != "\\":
            out.append(ord(c))
            i += 1
        elif text[i + 1:i + 2] == "\\":
            out.append(0x5C)
            i += 2
        elif text[i + 1:i + 2] == "x" and re.fullmatch(r"[0-9a-fA-F]{2}", text[i + 2:i + 4] or ""):
            out.append(int(text[i + 2:i + 4], 16))
            i += 4
        else:
            raise ValueError("bad escape in %r at %d" % (text, i))
    return bytes(out)


def parse(serial_text):
    """serial_text: the console as str with CR LF turned into LF. Returns (unframed, out, err) where unframed is the list of
    non-frame lines in order, and out/err are lists of decoded logical lines (bytes). Raises ValueError on a bad frame
    or a dangling continuation."""
    unframed, lines = [], {"O": [], "E": []}
    pending = {"O": None, "E": None}
    for line in serial_text.split("\n"):
        m = re.fullmatch(r"([OE])(\+?)(?: (.*))?", line, re.S)
        if not m:
            if line != "":
                unframed.append(line)
            continue
        tag, plus, text = m.group(1), m.group(2), m.group(3) or ""
        data = decode_text(text)
        cur = pending[tag] if pending[tag] is not None else b""
        cur += data
        if plus:
            pending[tag] = cur
        else:
            lines[tag].append(cur)
            pending[tag] = None
    if pending["O"] is not None or pending["E"] is not None:
        raise ValueError("dangling continuation")
    return unframed, lines["O"], lines["E"]

#!/usr/bin/env python3
"""Compares nanorust with nano in a simulated terminal. Prints a table.

Usage: compare.py [path to nanorust]
Takes about a minute and needs about 300 MB in the temporary folder.
"""

import fcntl
import os
import pty
import re
import select
import shutil
import statistics
import struct
import sys
import tempfile
import termios
import time

ROWS, COLS = 40, 140
LINES = 1_500_000
ESCAPES = re.compile(rb"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b[()].|\x1b[=>]")


class Editor:
    """A running editor. `seconds` is the time until `marker` was on screen."""

    def __init__(self, command, marker, limit=15):
        start = time.perf_counter()
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
            os.execvp(command[0], command)
        self.seconds = self.wait(marker, start, limit)

    def wait(self, marker, start, limit=15):
        """Until `marker` appears, or anything at all if it is empty."""
        output = b""
        while select.select([self.fd], [], [], start + limit - time.perf_counter())[0]:
            output += os.read(self.fd, 1 << 16)
            if marker in ESCAPES.sub(b"", output):
                return time.perf_counter() - start
        raise TimeoutError(f"{marker} did not appear: {output[-500:]}")

    def settle(self, quiet=0.03):
        while select.select([self.fd], [], [], quiet)[0]:
            os.read(self.fd, 1 << 16)

    def send(self, keys, marker=b""):
        self.settle()
        start = time.perf_counter()
        os.write(self.fd, keys)
        return self.wait(marker, start)

    def memory(self):
        with open(f"/proc/{self.pid}/smaps_rollup") as f:
            return next(int(l.split()[1]) / 1024 for l in f if l.startswith("Pss:"))

    def kill(self):
        # The way out is not measured, and an unsaved file is not kept.
        os.kill(self.pid, 9)
        os.waitpid(self.pid, 0)
        os.close(self.fd)


def main():
    nanorust = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/nanorust")
    # Line numbers and no wrapping for all. Colours cost nano time, and some
    # distributions leave them off.
    folder = tempfile.mkdtemp(prefix="nanorust-bench-")
    os.environ.update(XDG_CONFIG_HOME=folder, HOME=folder, TERM="xterm-256color")
    os.environ.pop("NO_COLOR", None)
    plain, colored = (os.path.join(folder, n) for n in ("plain.rc", "colored.rc"))
    with open(plain, "w") as f:
        f.write("set linenumbers\n")
    with open(colored, "w") as f:
        f.write('set linenumbers\ninclude "/usr/share/nano/*.nanorc"\n')
    editors = {
        "nanorust": [nanorust],
        "nano with colours": ["nano", "--rcfile=" + colored],
        "nano without": ["nano", "--rcfile=" + plain],
    }
    small, big, long = (os.path.join(folder, n) for n in ("small.yaml", "big.log", "long.json"))
    with open(small, "w") as f:
        f.write("first: QQ\n" + "key: [1, 'text', true] # note\n" * 200)
    with open(big, "w") as f:
        f.write("first QQ\n")
        f.writelines(f"{i:08} some text like in a log file, 64 bytes per line\n" for i in range(LINES))
        f.write("KKZZZZ\n")
    with open(long, "w") as f:
        f.write('{"first": "QQ"' + ', "key": "some value"' * 500_000 + "}\n")

    results = {}

    def add(name, unit, editor, values):
        results.setdefault((name, unit), {})[editor] = statistics.median(values)

    try:
        times = {name: [] for name in editors}
        # In turns, so that a slow moment hits all.
        for _ in range(30):
            for name, command in editors.items():
                editor = Editor([*command, small], b"QQ")
                times[name].append(editor.seconds * 1000)
                editor.kill()
        for name in editors:
            add("Startup until the text is visible", "ms", name, times[name])

        for name, command in editors.items():
            editor = Editor([*command, small], b"QQ")
            editor.settle()
            add("Memory, small file", "MB", name, [editor.memory()])
            add("Response to a typed letter", "ms", name,
                [editor.send(b"x") * 1000 for _ in range(50)])
            editor.kill()

        megabytes = round(os.path.getsize(big) / 1e6)
        series = {name: {} for name in editors}
        for _ in range(5):
            for name, command in editors.items():
                values = series[name]
                editor = Editor([*command, big], b"QQ")
                values.setdefault("open", []).append(editor.seconds * 1000)
                editor.settle()
                values.setdefault("memory", []).append(editor.memory())
                values.setdefault("find", []).append(editor.send(b"\x06ZZZZ\r", b"KK") * 1000)
                # Behind the word, which is still needed and selected in nanorust.
                editor.send(b"\x1b[F")
                editor.send(b"x")
                # nanorust draws only once, when the file is saved.
                done = b"" if name == "nanorust" else b"Wrote"
                values.setdefault("save", []).append(editor.send(b"\x13", done) * 1000)
                editor.kill()
        for name, values in series.items():
            add(f"Open {megabytes} MB, {LINES / 1e6:.1f} million lines", "ms", name, values["open"])
            add(f"Memory, {megabytes} MB file", "MB", name, values["memory"])
            add("Find a word at its end", "ms", name, values["find"])
            add("Save it", "ms", name, values["save"])

        megabytes = round(os.path.getsize(long) / 1e6)
        for name, command in editors.items():
            opened, typed = [], []
            for _ in range(3):
                editor = Editor([*command, long], b"QQ")
                opened.append(editor.seconds * 1000)
                editor.settle()
                editor.send(b"\x1b[F")
                typed += [editor.send(b"x") * 1000 for _ in range(5)]
                editor.kill()
            add(f"Open one line of {megabytes} MB", "ms", name, opened)
            add("Response to a letter at its end", "ms", name, typed)

        for name, command in editors.items():
            size = os.path.getsize(os.path.realpath(shutil.which(command[0])))
            add("Program size", "MB", name, [size / 1e6])
    finally:
        shutil.rmtree(folder)

    print(f"| | {' | '.join(editors)} |\n|---|{'---|' * len(editors)}")
    for (name, unit), values in results.items():
        cells = []
        for editor in editors:
            value = values[editor]
            digits = 0 if value >= 20 else 1
            text = f"{value:,.{digits}f} {unit}"
            cells.append(f"**{text}**" if value == min(values.values()) else text)
        print(f"| {name} | {' | '.join(cells)} |")


if __name__ == "__main__":
    main()

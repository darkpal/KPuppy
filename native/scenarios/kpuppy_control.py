"""Client for the KPuppy Native control channel (test builds only).

The app listens on TCP port 5787, accepts one text command per line and
answers with one JSON object per line (native/src/control.rs). Commands work
only after PAIR with the code shown on the TV screen.

Standard library only; Python 3.8+.
"""

import base64
import json
import socket
import time

PORT = 5787


class ControlError(Exception):
    pass


class Control:
    def __init__(self, host, port=PORT, timeout=15.0):
        self.sock = socket.create_connection((host, port), timeout=timeout)
        self.sock.settimeout(timeout)
        self.buffer = b""

    def close(self):
        try:
            self.sock.close()
        except OSError:
            pass

    def _line(self):
        while b"\n" not in self.buffer:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise ControlError("the app closed the connection")
            self.buffer += chunk
        line, self.buffer = self.buffer.split(b"\n", 1)
        return line.decode("utf-8")

    def call(self, command):
        """Sends one command and returns the decoded reply; raises on errors."""
        self.sock.sendall(command.encode("utf-8") + b"\n")
        reply = json.loads(self._line())
        if not reply.get("ok"):
            raise ControlError("{}: {}".format(command, reply.get("error", "failed")))
        return reply

    def pair(self, code):
        return self.call("PAIR {}".format(code.strip()))

    def info(self):
        return self.call("INFO")

    def stats(self):
        return self.call("STATS")

    def tree(self):
        return self.call("TREE")

    def player(self):
        return self.call("PLAYER")

    def press(self, button, pause=0.12):
        reply = self.call("PRESS {}".format(button))
        time.sleep(pause)
        return reply

    def screen(self, name, pause=0.3):
        reply = self.call("SCREEN {}".format(name))
        time.sleep(pause)
        return reply

    def snapshot(self, path):
        """Saves the current frame as PNG; returns (width, height, bytes)."""
        reply = self.call("SNAPSHOT")
        data = base64.b64decode(reply["base64"])
        with open(path, "wb") as f:
            f.write(data)
        return reply["width"], reply["height"], len(data)


def png_size(path):
    """(width, height) from a PNG file header."""
    with open(path, "rb") as f:
        head = f.read(24)
    if head[:8] != b"\x89PNG\r\n\x1a\n" or head[12:16] != b"IHDR":
        raise ControlError("{} is not a PNG file".format(path))
    return int.from_bytes(head[16:20], "big"), int.from_bytes(head[20:24], "big")

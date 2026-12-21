#!/usr/bin/env python3
"""Watches the app's player while someone else plays something: each
second the phase, position and buffer, and once the media server's first
events (addresses taken out). It presses nothing and starts nothing: the
owner chooses and plays, this only reads PLAYER over the control channel.
No titles, no addresses (the app's state has neither).

    python3 scenarios/watch_player.py --host <TV> --tv-ssh root@<TV> \\
        --tv-key <key> --code-path <app folder>/control-code --seconds 150 \\
        --out watch-out

It ends when a playback it saw closes, or after --seconds. Exit status: 0
if it saw a playback, 1 if none, 2 if the app could not be reached.
"""

import argparse
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from kpuppy_control import PORT, ControlError  # noqa: E402
from player import pair  # noqa: E402
from tv import TV  # noqa: E402


def run(args):
    os.makedirs(args.out, exist_ok=True)
    tv = TV(ssh=args.tv_ssh, identity=args.tv_key) if args.tv_ssh else None
    try:
        control, _ = pair(args, tv)
    except (OSError, ControlError) as e:
        print("cannot reach or pair with the app: {}".format(e), file=sys.stderr)
        return 2
    t0 = time.monotonic()
    samples = []
    events = []
    seen = False
    try:
        while time.monotonic() - t0 < args.seconds:
            p = control.player().get("player") or {}
            t = round(time.monotonic() - t0, 1)
            if p:
                if not seen:
                    print("{:6.1f} s  a playback is up".format(t), flush=True)
                seen = True
                sample = {
                    "t": t,
                    "phase": p.get("phase"),
                    "position": p.get("position"),
                    "buffered": p.get("buffered"),
                    "buffering": p.get("buffering"),
                    "live": p.get("trailer"),
                    "stream": p.get("stream"),
                    "video": "{}x{}".format(p.get("video_width"), p.get("video_height")),
                }
                samples.append(sample)
                for e in (p.get("events") or [])[len(events):]:
                    events.append(e)
                    print("{:6.1f} s  {}".format(t, e[:220]), flush=True)
                if len(samples) == 1 or samples[-2]["phase"] != sample["phase"]:
                    print("{:6.1f} s  phase {}".format(t, sample["phase"]), flush=True)
            elif seen:
                print("{:6.1f} s  the playback closed".format(t), flush=True)
                break
            time.sleep(1.0)
    except ControlError as e:
        print("control channel: {}".format(e), file=sys.stderr)
    finally:
        control.close()
    with open(os.path.join(args.out, "summary.json"), "w") as f:
        json.dump({"samples": samples, "events": events}, f, ensure_ascii=False, indent=2)
    return 0 if seen else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", required=True)
    ap.add_argument("--port", type=int, default=PORT)
    ap.add_argument("--code")
    ap.add_argument("--code-file")
    ap.add_argument("--tv-ssh")
    ap.add_argument("--tv-key")
    ap.add_argument("--code-path")
    ap.add_argument("--seconds", type=float, default=150.0)
    ap.add_argument("--out", default="watch-out")
    sys.exit(run(ap.parse_args()))


if __name__ == "__main__":
    main()

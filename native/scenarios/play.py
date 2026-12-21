#!/usr/bin/env python3
"""Player research (stage 3, native/SPEC.md section 7): asks a KPuppy
Native test build to play an open test stream one way (`PLAY <way>
<address>` on the control channel) and records what the app reports each
second: the stage, the video decoder and whether it is the TV's hardware
one, the position, buffering, the app's CPU load and errors.

    python3 scenarios/play.py --host <TV address> --tv-ssh root@<TV address> \\
        --tv-key <key> --code-path <app folder>/control-code --way gst

While it plays, the app's window is transparent with a panel at the bottom,
so the picture of the TV's video plane shows: only someone at the TV can
confirm it. The summary is printed and written to <out>/summary.json.
Exit status: 0 if the stream played with a hardware video decoder and the
position moved, 1 otherwise, 2 if the app could not be reached or paired.
"""

import argparse
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from kpuppy_control import PORT, Control, ControlError  # noqa: E402
from tv import TV  # noqa: E402

# Open test streams. KinoPub's own streams are HLS too: H.264 in MPEG-TS
# segments, several audio tracks in `hls4` (native/SPEC.md section 7).
STREAMS = {
    # Big Buck Bunny: H.264 and AAC in MPEG-TS segments, several qualities.
    "bbb": "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
    # Apple's example: fMP4 segments, H.264, alternative audio and subtitles.
    "bipbop": "https://devstreaming-cdn.apple.com/videos/streaming/examples/img_bipbop_adv_example_fmp4/master.m3u8",
}


def clock(ms):
    if ms is None:
        return "-"
    s = int(ms) // 1000
    return "{}:{:02d}".format(s // 60, s % 60)


def run(args):
    os.makedirs(args.out, exist_ok=True)
    code = args.code
    if not code and args.tv_ssh and args.code_path:
        code = TV(ssh=args.tv_ssh, identity=args.tv_key).read_app_file(args.code_path).strip()
    if not code:
        print("no pairing code: pass --code or --tv-ssh with --code-path", file=sys.stderr)
        return 2
    try:
        control = Control(args.host, args.port)
        control.call("PING")
        control.pair(code)
    except (OSError, ControlError) as e:
        print("cannot reach or pair with the app at {}:{}: {}".format(args.host, args.port, e), file=sys.stderr)
        return 2

    address = STREAMS.get(args.stream, args.stream)
    summary = {"way": args.way, "stream": args.stream, "samples": []}
    try:
        control.call("PLAY {} {}".format(args.way, address))
        started = time.time()
        last = None
        actions = []
        for part in filter(None, (a.strip() for a in args.actions.split(";"))):
            at, what = part.split(":", 1)
            actions.append((float(at), what.strip()))
        while time.time() - started < args.seconds:
            time.sleep(1.0)
            while actions and time.time() - started >= actions[0][0]:
                at, what = actions.pop(0)
                control.call("PLAY {}".format(what))
                print("{:5.1f} s  asked: {}".format(time.time() - started, what), flush=True)
            p = control.player().get("player") or {}
            last = p
            sample = {
                "t": round(time.time() - started, 1),
                "stage": p.get("stage"),
                "position_ms": p.get("position_ms"),
                "buffering": p.get("buffering"),
                "cpu_percent": p.get("cpu_percent"),
                "memory_mb": p.get("memory_mb"),
            }
            summary["samples"].append(sample)
            print(
                "{:5.1f} s  {:9} {:>6} / {:<6} buffer {:>4}  cpu {:>5}  free {:>5}  decoder {} ({})".format(
                    sample["t"],
                    p.get("stage") or "-",
                    clock(p.get("position_ms")),
                    clock(p.get("duration_ms")),
                    "-" if p.get("buffering") is None else "{} %".format(p.get("buffering")),
                    "-" if p.get("cpu_percent") is None else "{:.0f} %".format(p.get("cpu_percent")),
                    "-" if p.get("memory_mb") is None else "{} MB".format(p.get("memory_mb")),
                    p.get("video_decoder") or "-",
                    {True: "hardware", False: "software"}.get(p.get("hardware"), "?"),
                ),
                flush=True,
            )
            if p.get("stage") == "failed" and not args.keep_on_error:
                break
        summary["last"] = last
        if not args.keep_playing:
            control.call("PLAY stop")
    except (OSError, ControlError) as e:
        summary["error"] = str(e)
        print("control channel: {}".format(e), file=sys.stderr)
    finally:
        control.close()

    last = summary.get("last") or {}
    positions = [s["position_ms"] for s in summary["samples"] if s["stage"] == "playing" and s["position_ms"] is not None]
    moved = (max(positions) - min(positions)) / 1000 if len(positions) > 1 else 0
    cpu = [s["cpu_percent"] for s in summary["samples"] if s["stage"] == "playing" and s["cpu_percent"] is not None]
    checks = [
        ("the stream played", any(s["stage"] == "playing" for s in summary["samples"]), last.get("stage")),
        ("no error", not last.get("error") and "error" not in summary, last.get("error") or summary.get("error")),
    ]
    if args.way.startswith("gst") or args.way == "luna":
        # The media server (ums) plays in its own process: no position or
        # decoder reaches the app through the C client.
        checks[1:1] = [
            ("the position moved", moved >= min(5.0, args.seconds / 4), "{:.1f} s".format(moved)),
        ]
        if args.way.startswith("gst"):
            checks[2:2] = [
                ("the video decoder is the TV's hardware one", last.get("hardware") is True, last.get("video_decoder")),
            ]
    summary["checks"] = [{"name": n, "passed": bool(ok), "detail": d} for n, ok, d in checks]
    summary["cpu_percent_avg"] = round(sum(cpu) / len(cpu), 1) if cpu else None
    print()
    for n, ok, d in checks:
        print("{} {} — {}".format("PASS" if ok else "FAIL", n, d))
    print("library: {}".format(last.get("library")))
    print("elements: {}".format(" → ".join(last.get("elements") or [])))
    print("app CPU while playing: {}".format("-" if not cpu else "{:.0f} % on average".format(summary["cpu_percent_avg"])))
    for w in last.get("warnings") or []:
        print("warning: {}".format(w))
    for n in last.get("notes") or []:
        print("note: {}".format(n))
    with open(os.path.join(args.out, "summary.json"), "w") as f:
        json.dump(summary, f, ensure_ascii=False, indent=2)
    return 0 if all(ok for _, ok, _ in checks) else 1


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--host", default="127.0.0.1", help="the TV's address, or 127.0.0.1 for a desktop build")
    p.add_argument("--port", type=int, default=PORT)
    p.add_argument("--code", help="the pairing code shown on the screen")
    p.add_argument("--tv-ssh", help="user@host of the TV's root SSH, to read the code file there")
    p.add_argument("--code-path", help="path of control-code on the TV")
    p.add_argument("--tv-key", help="SSH key for the TV")
    p.add_argument("--way", default="gst", help="how to play: gst, gst-native, gst-plain, ums or luna")
    p.add_argument(
        "--actions",
        default="",
        help="luna only: what to do and when, e.g. '10:seek 120;20:pause;25:resume;30:audio 1' (seconds into the run)",
    )
    p.add_argument("--stream", default="bbb", help="bbb, bipbop or an address")
    p.add_argument("--seconds", type=float, default=40, help="how long to watch")
    p.add_argument("--keep-playing", action="store_true", help="leave the stream playing at the end")
    p.add_argument("--keep-on-error", action="store_true", help="keep polling after an error")
    p.add_argument("--out", default="play-out", help="folder for summary.json")
    sys.exit(run(p.parse_args()))


if __name__ == "__main__":
    main()

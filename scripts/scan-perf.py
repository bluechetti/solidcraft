#!/usr/bin/env python3
"""Times a scan the way a person works with it, so two machines can be compared.

Drives a running SolidCraft over its control channel (docs/control-protocol.md):

  1. inserts a mesh (`file.insert_mesh`), timed
  2. runs Find All (`scan.find_all`), timed, with the profiler's top spans
  3. orbits the camera for a few seconds and reads `ui.inspect`'s `frame_rate`
     (median, 95th percentile, slowest 1 %, worst frame)
  4. takes a screenshot

and writes one JSON file of the results. Start the app first, for example:

  export SOLIDCRAFT_CONTROL_TOKEN=$(openssl rand -hex 32)
  HOME=/tmp/sc-perf SOLIDCRAFT_NO_TELEMETRY=1 target/profiling/solidcraft --control 47800

(a home of its own, so a recover-unsaved prompt or the usage notice can't block the run; the
exported token is how the script finds its way in, as the token file lands under that home)

then, in a shell with the same token:

  python3 scripts/scan-perf.py --port 47800 --mesh ~/scans/car-rim.stl --out perf-air.json

Only the standard library is used. The machine (model, cores, memory, on battery or not) goes
into the results, as a laptop on battery or a warm one runs slower.
"""

import argparse
import json
import math
import os
import platform
import socket
import subprocess
import sys
import time
from pathlib import Path


class Control:
    """One authenticated connection to the control channel: JSON lines both ways."""

    def __init__(self, port, token, timeout):
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=timeout)
        self.file = self.sock.makefile("rwb")
        self.token = token
        self.next_id = 0

    def call(self, method, params=None):
        self.next_id += 1
        request = {"id": self.next_id, "method": method, "params": params or {}}
        if self.token is not None:
            request["token"], self.token = self.token, None
        self.file.write((json.dumps(request) + "\n").encode())
        self.file.flush()
        while True:
            line = self.file.readline()
            if not line:
                raise RuntimeError(f"{method}: the app closed the connection")
            reply = json.loads(line)
            # Skip anything that answers another request (events, late replies).
            if reply.get("id") in (None, self.next_id):
                break
        if reply.get("ok") is False or "error" in reply:
            raise RuntimeError(f"{method}: {reply.get('error', reply)}")
        return reply.get("result", reply)

    def timed(self, method, params=None):
        start = time.perf_counter()
        result = self.call(method, params)
        return result, (time.perf_counter() - start) * 1000.0

    def execute(self, command, params=None):
        return self.timed("engine.execute", {"command": command, "params": params or {}})

    def wait_idle(self, limit_s):
        """Waits for a file load or other background work the UI reports as busy."""
        start = time.perf_counter()
        while time.perf_counter() - start < limit_s:
            ui = self.call("ui.inspect")
            if not ui.get("file_busy") and not (ui.get("preview") or {}).get("busy"):
                return (time.perf_counter() - start) * 1000.0
            time.sleep(0.05)
        raise RuntimeError(f"still busy after {limit_s} s")


def token_for(port, given):
    if given:
        return given
    if os.environ.get("SOLIDCRAFT_CONTROL_TOKEN"):
        return os.environ["SOLIDCRAFT_CONTROL_TOKEN"]
    folder = os.environ.get("SOLIDCRAFT_CONTROL_DIR")
    candidates = [Path(folder)] if folder else []
    candidates += [
        Path.home() / "Library/Application Support/SolidCraft/control",
        Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "solidcraft/control",
    ]
    for c in candidates:
        f = c / f"{port}.token"
        if f.is_file():
            return f.read_text().strip()
    sys.exit(f"no token: pass --token, set SOLIDCRAFT_CONTROL_TOKEN, or start the app with --control {port}")


def sh(*cmd):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=10).stdout.strip()
    except (OSError, subprocess.SubprocessError):
        return ""


def machine():
    info = {"system": platform.system(), "arch": platform.machine()}
    if platform.system() == "Darwin":
        info["cpu"] = sh("sysctl", "-n", "machdep.cpu.brand_string")
        info["model"] = sh("sysctl", "-n", "hw.model")
        info["performance_cores"] = sh("sysctl", "-n", "hw.perflevel0.physicalcpu")
        info["efficiency_cores"] = sh("sysctl", "-n", "hw.perflevel1.physicalcpu")
        mem = sh("sysctl", "-n", "hw.memsize")
        info["memory_gb"] = round(int(mem) / 2**30) if mem.isdigit() else None
        batt = sh("pmset", "-g", "batt")
        info["power"] = "battery" if "Battery Power" in batt else "ac" if batt else None
        info["thermal"] = sh("pmset", "-g", "therm")
    info["load_1m"] = round(os.getloadavg()[0], 2) if hasattr(os, "getloadavg") else None
    return info


def orbit(ctl, seconds, step_s):
    """Turns the view once around the model over `seconds`, one camera step per `step_s`,
    and returns the readout's summary of the frames it drew."""
    # Off for a frame and on again: the readout starts a new history (docs/control-protocol.md).
    ctl.call("ui.prefs", {"show_frame_rate": False})
    time.sleep(0.2)
    ctl.call("ui.prefs", {"show_frame_rate": True})
    start_cam = ctl.call("ui.camera", {"fit": True})
    yaw0 = float(start_cam.get("yaw", 0.0)) if isinstance(start_cam, dict) else 0.0
    steps = max(1, int(seconds / step_s))
    start = time.perf_counter()
    for i in range(steps + 1):
        ctl.call("ui.camera", {"yaw": yaw0 + 2 * math.pi * i / steps})
        delay = start + (i + 1) * step_s - time.perf_counter()
        if delay > 0:
            time.sleep(delay)
    time.sleep(0.1)
    frames = ctl.call("ui.inspect").get("frame_rate")
    if frames is None:
        raise RuntimeError("ui.inspect has no frame_rate: this build predates it (branch air-frame-stats)")
    return frames


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("--token")
    ap.add_argument("--mesh", required=True, help="scan to insert (STL, PLY, OBJ)")
    ap.add_argument("--units", help="the mesh's units when not mm (m, cm, in)")
    ap.add_argument("--orbit-seconds", type=float, default=6.0)
    ap.add_argument("--orbit-step-ms", type=float, default=8.0)
    ap.add_argument("--skip-find-all", action="store_true")
    ap.add_argument("--screenshot", help="PNG path (default: beside --out)")
    ap.add_argument("--out", required=True, help="results JSON")
    ap.add_argument("--timeout", type=float, default=600.0, help="seconds to wait for one reply")
    args = ap.parse_args()

    mesh = Path(args.mesh).expanduser().resolve()
    out = Path(args.out).expanduser().resolve()
    shot = Path(args.screenshot).expanduser().resolve() if args.screenshot else out.with_suffix(".png")
    ctl = Control(args.port, token_for(args.port, args.token), args.timeout)

    results = {
        "when": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "machine": machine(),
        "mesh": {"name": mesh.name, "bytes": mesh.stat().st_size},
        "steps": {},
    }
    steps = results["steps"]

    def step(name, fn):
        print(f"{name}…", flush=True)
        try:
            steps[name] = fn()
        except (RuntimeError, OSError, ValueError) as e:
            steps[name] = {"error": str(e)}
        print(f"  {json.dumps(steps[name])[:300]}", flush=True)

    ctl.execute("diagnostics.profile", {"reset": True, "enabled": True})[0]

    def insert():
        params = {"path": str(mesh)}
        if args.units:
            params["units"] = args.units
        result, ms = ctl.execute("file.insert_mesh", params)
        settle = ctl.wait_idle(args.timeout)
        return {"reply_ms": round(ms, 1), "until_idle_ms": round(ms + settle, 1)}

    step("insert_mesh", insert)
    step("idle_frames", lambda: orbit(ctl, 1.0, 0.25))

    if not args.skip_find_all:
        def find_all():
            ctl.execute("diagnostics.profile", {"reset": True, "enabled": True})[0]
            _, ms = ctl.execute("scan.find_all", {})
            settle = ctl.wait_idle(args.timeout)
            top = ctl.execute("diagnostics.profile", {"top": 10})[0]
            return {"reply_ms": round(ms, 1), "until_idle_ms": round(ms + settle, 1), "profile_top": top}

        step("find_all", find_all)

    step("orbit", lambda: orbit(ctl, args.orbit_seconds, args.orbit_step_ms / 1000.0))

    def inspect():
        ui = ctl.call("ui.inspect")
        return {k: ui.get(k) for k in ("renderer", "adapter", "draw", "display_lod", "build_ms", "viewport")}

    step("view", inspect)
    step("screenshot", lambda: ctl.call("ui.screenshot", {"path": str(shot)}))

    out.write_text(json.dumps(results, indent=2))
    orbit_r = steps.get("orbit", {})
    print(
        f"\n{results['machine'].get('cpu', '?')} ({results['machine'].get('power', '?')}): "
        f"insert {steps.get('insert_mesh', {}).get('until_idle_ms', '?')} ms, "
        f"Find All {steps.get('find_all', {}).get('until_idle_ms', '–')} ms, "
        f"orbit median {orbit_r.get('median_ms', '?')} ms / p95 {orbit_r.get('p95_ms', '?')} ms / "
        f"worst {orbit_r.get('worst_ms', '?')} ms over {orbit_r.get('frames', '?')} frames\n→ {out}"
    )


if __name__ == "__main__":
    main()

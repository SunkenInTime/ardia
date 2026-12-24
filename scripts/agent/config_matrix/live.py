#!/usr/bin/env python3
"""live.py --old OLD.app --new NEW.app --out DIR --seed-from DIR [--only N[,N...]] [--triage] [--list]

Live half of the configuration-matrix checker. Runs on a Mac with a screen (mini) under the pointer lock.
Seeds the old React Native app and the GPUI port from one RN session.json per configuration, drives the same
real input in both (cua-driver), and captures each key window over a fixed colour backdrop with WindowServer
(real Liquid Glass). The sidebar is hidden with cmd-S and floated by hovering the window edge. Minimalism's
cmd-T is also reached the way a person does it: minimalism off, cmd-T, minimalism on (ctrl-cmd-M), cmd-T.
Checks the command-bar chips at rest against the old app (tint, rim, banding), the sidebar material, anything
drawn under the command bar, and times the port's folds from its own trace (ARDIA_PROFILE=trace, frame.main).
--triage replays the layout-only motion findings with real input in both apps and writes burst sheets.
--chip-baseline FILE fails on chip rows not in FILE and on rows in FILE that no longer show.
--write-chip-baseline FILE --build-note TEXT records this run's chip rows with the port binary's sha256; write it
only from a port build that has w96's chip-glass fixes.
Writes findings.json, *-pair.png (old | port | difference) and *-burst.png to DIR.
"""
import argparse
import colorsys
import glob
import hashlib
import json
import os
import plistlib
import shutil
import signal
import socket
import subprocess
import sys
import time

CUA = os.path.expanduser("~/.local/bin/cua-driver")
HERE = os.path.dirname(os.path.abspath(__file__))
FRAME = (200, 120, 1200, 780)
PORT = 8897
AXES = [
    ("layout", ["sidebar", "top"]),
    ("sidebar", ["docked", "floating", "hidden"]),
    ("minimalism", ["off", "on"]),
    ("theme", ["light", "dark"]),
    ("page", ["site", "new-tab"]),
]
OWNER_CONFIGS = [
    {"layout": "sidebar", "sidebar": "floating", "minimalism": "off", "theme": "dark", "page": "site", "address": "sidebar"},
    {"layout": "top", "sidebar": "docked", "minimalism": "on", "theme": "dark", "page": "new-tab"},
    {"layout": "sidebar", "sidebar": "docked", "minimalism": "off", "theme": "dark", "page": "site", "address": "sidebar"},
]
COLORS = ["#e8553f", "#f2b632", "#3fae5a", "#2f7de1", "#8f4fd6", "#e0e0e0", "#333333", "#1aa3a3"]
CHIP_ROW = {"inset": 14, "height": 32, "below": 14, "add": 181, "go": 99, "mic": 32, "mic_gap": 8}
CHIP_TOLERANCE = {"tint": 6.0, "rim": (0.6, 1.6), "band": 10.0}
FRAME_BUDGET_MS = 1000 / 120
FOLD_MS = 150
MIN_FOLD_FRAMES = int(FOLD_MS / FRAME_BUDGET_MS * 0.85)
TRIAGE = [
    ("hold-to-group, minimalism", {"layout": "sidebar", "sidebar": "docked", "minimalism": "on", "theme": "light", "page": "site"}, "hold"),
    ("hold-to-group, Arc address bar", {"layout": "sidebar", "sidebar": "docked", "minimalism": "off", "theme": "light", "page": "site", "address": "sidebar"}, "hold"),
    ("scroll, minimalism", {"layout": "sidebar", "sidebar": "docked", "minimalism": "on", "theme": "light", "page": "site", "tabs": 40}, "scroll"),
    ("scroll, Arc address bar", {"layout": "sidebar", "sidebar": "docked", "minimalism": "off", "theme": "light", "page": "site", "address": "sidebar", "tabs": 40}, "scroll"),
    ("pin, Arc address bar", {"layout": "sidebar", "sidebar": "docked", "minimalism": "off", "theme": "light", "page": "site", "address": "sidebar"}, "pin"),
    ("new tab, minimalism", {"layout": "sidebar", "sidebar": "docked", "minimalism": "on", "theme": "light", "page": "site"}, "newtab"),
    ("new tab, top strip", {"layout": "top", "sidebar": "docked", "minimalism": "off", "theme": "light", "page": "site"}, "newtab"),
    ("strip reorder drag", {"layout": "top", "sidebar": "docked", "minimalism": "off", "theme": "light", "page": "site"}, "strip-drag"),
    ("zoom popover glass, Arc address bar", {"layout": "sidebar", "sidebar": "docked", "minimalism": "off", "theme": "light", "page": "site", "address": "sidebar"}, "zoom"),
]


def pairwise(sizes):
    n = len(sizes)
    open_pairs = {(i, a, j, b) for i in range(n) for j in range(i + 1, n) for a in range(sizes[i]) for b in range(sizes[j])}
    rows = [[0] * n]

    def strike(row):
        for i in range(n):
            for j in range(i + 1, n):
                open_pairs.discard((i, row[i], j, row[j]))

    strike(rows[0])
    while open_pairs:
        i, a, j, b = min(open_pairs)
        row = [None] * n
        row[i], row[j] = a, b
        for k in range(n):
            if row[k] is not None:
                continue

            def gain(v):
                total = 0
                for m, s in enumerate(row):
                    if s is None:
                        continue
                    key = (m, s, k, v) if m < k else (k, v, m, s)
                    total += key in open_pairs
                return (total, -v)

            row[k] = max(range(sizes[k]), key=gain)
        strike(row)
        rows.append(row)
    return [{AXES[k][0]: AXES[k][1][v] for k, v in enumerate(r)} for r in rows] + [dict(c) for c in OWNER_CONFIGS]


EXTRA_KEYS = ("address", "tabs")


def label(config):
    return " ".join([f"{k}={config[k]}" for k, _ in AXES] + [f"{k}={config[k]}" for k in EXTRA_KEYS if k in config])


def slug(config):
    return "-".join([str(config[k]) for k, _ in AXES] + [f"{k}-{config[k]}" for k in EXTRA_KEYS if k in config])


def needs_folds(config):
    return config["layout"] == "sidebar" and config["sidebar"] == "docked"


def geometry_needs(config, triage=False):
    probes = [] if triage else [p for p, _ in probe_script(config) if p.startswith("cmd-")]
    return probes, triage or needs_folds(config)


def missing_geometry(geometry, configs, triage=False):
    missing = []
    for config in configs:
        probes, folds = geometry_needs(config, triage)
        for probe in probes + (["folds"] if folds else []):
            if f"{label(config)}|{probe}" not in geometry:
                missing.append(f"{label(config)}|{probe}")
    return missing


def cua(tool, args, timeout=60):
    p = subprocess.run([CUA, tool, json.dumps(args)], capture_output=True, text=True, timeout=timeout)
    try:
        return json.loads(p.stdout.strip())
    except Exception:
        return {"raw": p.stdout[-300:], "err": p.stderr[-300:]}


def session(template, config, now):
    s = json.loads(json.dumps(template))
    window = s["windows"][0]
    wid = window["id"]
    count = int(config.get("tabs", 8))
    tabs = []
    for i in range(count):
        tabs.append({
            "id": f"tab-w97-{i}", "windowId": wid, "profileId": "default",
            "url": f"http://127.0.0.1:{PORT}/{i % len(COLORS)}.html", "title": f"Page {i}", "favicon": None,
            "pin": None, "muted": False, "zoom": 1, "customTitle": None, "customIcon": None,
            "pinnedUrl": None, "page": {"kind": "idle"}, "openerId": None,
            "createdAt": now - 1000 * (count + 20 - i), "lastActiveAt": now - 1000 * (count + 20 - i), "engine": "chromium",
        })
    if config["page"] == "new-tab":
        tabs.append(dict(tabs[0], id="tab-w97-ntp", url="", title="New Tab", page={"kind": "idle"}, createdAt=now, lastActiveAt=now))
    active = "tab-w97-ntp" if config["page"] == "new-tab" else "tab-w97-0"
    s["tabs"] = tabs
    s["groups"] = [
        {"id": "g-w97-outer", "windowId": wid, "profileId": "default", "name": "Outer", "icon": None, "color": None,
         "collapsed": False, "pinned": False, "tabIds": ["tab-w97-2", "tab-w97-3", "tab-w97-4"], "createdAt": now - 500},
        {"id": "g-w97-inner", "windowId": wid, "profileId": "default", "name": "Inner", "icon": None, "color": None,
         "collapsed": False, "pinned": False, "tabIds": ["tab-w97-3", "tab-w97-4"], "parentId": "g-w97-outer", "createdAt": now - 400},
    ]
    window["tabIds"] = [t["id"] for t in tabs]
    window["activeTabIds"] = {"default": active}
    window["frame"] = list(FRAME)
    s["splits"] = []
    s["closedTabs"] = []
    s["pinChoices"] = {}
    s["settings"].update({
        "tabLayout": config["layout"],
        "autoHideTabs": False,
        "minimalismMode": config["minimalism"] == "on",
        "appearance": config["theme"],
        "addressBar": config.get("address", "toolbar"),
        "restoreSession": True,
        "warnBeforeQuitting": False,
        "warnBeforeClosingWindow": False,
        "warnBeforeClosingLastTab": False,
    })
    return s


def data_dir(app):
    with open(os.path.join(app, "Contents", "Info.plist"), "rb") as f:
        env = plistlib.load(f).get("LSEnvironment", {})
    data = env.get("ARDIA_DATA_DIR")
    if not data:
        raise SystemExit(f"{app} has no LSEnvironment ARDIA_DATA_DIR; give every test copy its own data dir")
    return data


def seed(data, template_dir, config):
    if os.path.isdir(data):
        shutil.rmtree(data)
    os.makedirs(data)
    now = int(time.time() * 1000)
    supplied = os.path.join(template_dir, "session.json") if template_dir else None
    path = supplied if supplied and os.path.exists(supplied) else os.path.join(HERE, "session-template.json")
    with open(path) as f:
        template = json.load(f)
    with open(os.path.join(data, "session.json"), "w") as f:
        json.dump(session(template, config, now), f)
    with open(os.path.join(data, "onboarding.json"), "w") as f:
        json.dump({"startedAt": now, "completedAt": now, "version": 1}, f)
    with open(os.path.join(data, "telemetry.json"), "w") as f:
        json.dump({"sharing": False, "installId": None, "decidedAt": now, "askDoneAt": now}, f)


def pages(root):
    os.makedirs(root, exist_ok=True)
    for i, c in enumerate(COLORS):
        with open(os.path.join(root, f"{i}.html"), "w") as f:
            f.write(f"<!doctype html><title>Page {i}</title><body style='margin:0;background:{c};font:40px -apple-system'><p style='padding:40px'>Page {i}</p>")
    return subprocess.Popen([sys.executable, "-m", "http.server", str(PORT), "--bind", "127.0.0.1", "--directory", root],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def main_window(pid, deadline=25):
    end = time.time() + deadline
    while time.time() < end:
        wins = cua("list_windows", {"pid": pid}).get("windows", [])
        wins = [w for w in wins if w.get("layer") == 0 and w["bounds"]["width"] > 600]
        if wins:
            return max(wins, key=lambda w: w["bounds"]["width"] * w["bounds"]["height"])["window_id"]
        time.sleep(0.5)
    return None


def running(exe):
    table = subprocess.run(["ps", "-axww", "-o", "pid=,ppid=,command="], capture_output=True, text=True, errors="surrogateescape", check=True).stdout
    rows = [line.split(None, 2) for line in table.split("\n")]
    return {int(row[0]): int(row[1]) for row in rows if len(row) == 3 and row[2].strip() == exe}


def launch(app, env):
    app = os.path.realpath(app)
    exe_dir = os.path.join(app, "Contents", "MacOS")
    exe = os.path.join(exe_dir, os.listdir(exe_dir)[0])
    before = running(exe)
    args = ["open", "-g", "-n"]
    for key, value in env.items():
        args += ["--env", f"{key}={value}"]
    subprocess.run(args + [app], check=True)
    end = time.time() + 30
    while time.time() < end:
        now = running(exe)
        mains = [pid for pid, parent in now.items() if parent not in now and pid not in before]
        if mains:
            return mains[0]
        time.sleep(0.5)
    raise RuntimeError(f"{app} did not start")


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


def stop(pid, graceful=None):
    if graceful:
        graceful()
        for _ in range(40):
            if not alive(pid):
                return
            time.sleep(0.25)
    try:
        os.kill(pid, signal.SIGTERM)
    except ProcessLookupError:
        return
    for _ in range(40):
        if not alive(pid):
            return
        time.sleep(0.25)
    try:
        os.kill(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass


def control(data, actions):
    path = os.path.join(data, "ArdiaControl.sock")
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(5)
    s.connect(path)
    s.sendall((json.dumps({"id": 1, "method": "input", "params": {"actions": actions}}) + "\n").encode())
    data = b""
    while not data.endswith(b"\n"):
        chunk = s.recv(65536)
        if not chunk:
            break
        data += chunk
    s.close()
    return data.decode().strip()


class Session:
    def __init__(self, app, tag, template_dir, config, backdrop, env=None):
        self.app = app
        self.tag = tag
        self.data = data_dir(app)
        self.config = config
        seed(self.data, template_dir, config)
        self.pid = launch(app, env or {})
        self.wid = main_window(self.pid)
        if not self.wid:
            raise RuntimeError(f"{app} opened no window")
        x, y, w, h = FRAME
        cua("set_window_frame", {"pid": self.pid, "window_id": self.wid, "x": x, "y": y, "width": w, "height": h})
        self.pattern = subprocess.Popen([backdrop, str(x - 40), str(y - 40), str(w + 80), str(h + 80), str(self.wid), "600"],
                                        stdout=subprocess.PIPE, text=True)
        self.pattern.stdout.readline()
        cua("bring_to_front", {"pid": self.pid, "window_id": self.wid})
        self.settle(4)
        size = cua("get_screen_size", {})
        self.k = float(size.get("scale_factor") or size.get("scale") or 2.0)
        self.px = None

    def settle(self, longest):
        end = time.time() + longest
        shot = os.path.join(self.data, "settle.png")
        previous = None
        while time.time() < end:
            cua("get_window_state", {"pid": self.pid, "window_id": self.wid, "include_accessibility_tree": False, "screenshot_out_file": shot})
            try:
                with open(shot, "rb") as handle:
                    now = handle.read()
            except OSError:
                now = None
            if now is not None and now == previous:
                return
            previous = now
            time.sleep(0.2)

    def keys(self, combo, wait=1.2):
        cua("hotkey", {"pid": self.pid, "window_id": self.wid, "keys": combo, "delivery_mode": "foreground"})
        self.settle(wait)

    def pointer(self, x, y):
        cua("move_cursor", {"x": x * self.k, "y": y * self.k, "scope": "desktop", "delivery_mode": "foreground"})

    def away(self):
        x, y, w, h = FRAME
        self.pointer(x + w - 60, y + h - 60)
        self.settle(0.4)

    def edge(self):
        x, y, w, h = FRAME
        self.pointer(x + 3, y + h / 2)
        self.pointer(x + 1, y + h / 2 + 2)
        self.settle(1.6)

    def shoot(self, out):
        cua("get_window_state", {"pid": self.pid, "window_id": self.wid, "include_accessibility_tree": False, "screenshot_out_file": out})
        if os.path.exists(out) and self.px is None:
            from PIL import Image
            self.px = Image.open(out).size[0] / FRAME[2]
        return os.path.exists(out)

    def close(self, graceful=False):
        quit_keys = (lambda: self.keys(["cmd", "q"], 0.5)) if graceful else None
        try:
            self.pattern.terminate()
        except Exception:
            pass
        stop(self.pid, quit_keys)


def probe_script(config):
    steps = [("rest", None)]
    hides = config["layout"] == "sidebar" and config["sidebar"] != "docked"
    if hides and config["sidebar"] == "floating":
        steps.append(("reveal", "edge"))
    steps.append(("cmd-l", ["cmd", "l"]))
    steps.append(("cmd-t", ["cmd", "t"]))
    if config["minimalism"] == "on":
        steps.append(("cmd-t-engine-page", "engine-page"))
    return steps


def drive(session, folder):
    config = session.config
    shots = {}
    if config["layout"] == "sidebar" and config["sidebar"] != "docked":
        session.away()
        session.keys(["cmd", "s"], 1.5)
    for name, act in probe_script(config):
        session.away()
        if act == "edge":
            session.edge()
        elif act == "engine-page":
            session.keys(["ctrl", "cmd", "m"], 1.2)
            session.keys(["cmd", "t"], 1.5)
            session.keys(["escape"], 0.8)
            session.keys(["ctrl", "cmd", "m"], 1.2)
            session.keys(["cmd", "t"], 1.8)
        elif act:
            session.keys(act, 1.8)
        out = os.path.join(folder, f"{name}-{session.tag}.png")
        if session.shoot(out):
            shots[name] = out
        if act and act != "edge":
            session.keys(["escape"], 0.8)
    return shots


def front_pid():
    asn = subprocess.run(["lsappinfo", "front"], capture_output=True, text=True).stdout.strip()
    info = subprocess.run(["lsappinfo", "info", "-only", "pid", asn], capture_output=True, text=True).stdout
    try:
        return int(info.strip().split("=")[-1])
    except ValueError:
        return None


def make_front(pid, wid):
    subprocess.run(["osascript", "-e", f'tell application "System Events" to set frontmost of (first process whose unix id is {pid}) to true'],
                   capture_output=True, timeout=20)
    cua("bring_to_front", {"pid": pid, "window_id": wid})
    end = time.time() + 2
    while time.time() < end:
        if front_pid() == pid:
            return True
        time.sleep(0.1)
    return front_pid() == pid


def fold_targets(geometry, config):
    key = f"{label(config)}|folds"
    shapes = geometry.get(key) or {}
    outer, inner = shapes.get("outer"), shapes.get("inner")
    if not outer or not inner:
        return None, f"the command-bar geometry has no folder headers for {key}; rerun the geometry dump"
    return (outer["click"], inner["click"]), None


def time_folds(new_app, template_dir, config, backdrop, folder, geometry):
    result = {"folds": []}
    targets, problem = fold_targets(geometry, config)
    if problem:
        result["error"] = problem
        return result
    (ox, oy), (ix, iy) = targets
    session = Session(new_app, "new", template_dir, config, backdrop, {"ARDIA_PROFILE": "trace"})
    try:
        session.away()
        session.shoot(os.path.join(folder, "folds-rest-new.png"))
        plan = [("outer fold", ox, oy), ("outer unfold", ox, oy), ("inner fold", ix, iy), ("inner unfold", ix, iy)]
        for name, x, y in plan:
            front = make_front(session.pid, session.wid)
            reply = control(session.data, [{"type": "click", "x": x, "y": y}])
            result["folds"].append({"name": name, "x": round(x, 1), "y": round(y, 1), "app_frontmost": front, "frontmost_pid": front_pid(), "reply": reply[:80]})
            time.sleep(1.6)
    finally:
        session.close(graceful=True)
    traces = sorted(glob.glob(os.path.join(session.data, "profile-*.json")))
    if not traces:
        result["error"] = "the port wrote no trace (ARDIA_PROFILE=trace) on quit"
        return result
    result["trace"] = traces[-1]
    events = json.load(open(traces[-1]))
    events = events if isinstance(events, list) else events.get("traceEvents", [])
    frames = sorted((e for e in events if e.get("name") == "frame.main"), key=lambda e: e["ts"])
    draws = [e for e in events if e.get("name") == "frame.main.draw"]
    requests = sorted((e for e in events if e.get("name") == "control.request"), key=lambda e: e["ts"])
    for fold, request in zip(result["folds"], requests[-len(result["folds"]):]):
        t0 = request["ts"]
        window = [f for f in frames if t0 <= f["ts"] <= t0 + 400000]
        gaps = [(b["ts"] - a["ts"]) / 1000 for a, b in zip(window, window[1:])]
        worst_draw = max((d["dur"] / 1000 for d in draws if any(f["ts"] - 1 <= d["ts"] <= f["ts"] + f.get("dur", 0) + 1 for f in window)), default=0)
        fold.update({"frames": len(window), "worst_gap_ms": round(max(gaps, default=0), 1), "worst_draw_ms": round(worst_draw, 1)})
    return result


def saturation(img, box):
    from PIL import Image
    crop = img.crop(box).convert("RGB").resize((60, 120), Image.BILINEAR)
    values = [colorsys.rgb_to_hsv(r / 255, g / 255, b / 255)[1] for r, g, b in crop.getdata()]
    return sum(values) / len(values)


def chip_metrics(img, box, k):
    import numpy as np
    x0, y0, x1, y1 = [int(v) for v in box]
    a = np.asarray(img.convert("RGB"), dtype=np.float32)
    lum = a.mean(axis=2)
    pad = int(4 * k)
    inner = lum[y0 + pad:y1 - pad, x0 + pad:x1 - pad]
    above = lum[max(0, y0 - int(8 * k)):y0 - int(3 * k), x0:x1]
    if inner.size == 0 or above.size == 0:
        return None
    tint = float(np.median(inner) - np.median(above))
    gy = np.abs(np.diff(lum[y0 - 2:y1 + 2, x0:x1], axis=0))
    gx = np.abs(np.diff(lum[y0:y1, x0 - 2:x1 + 2], axis=1))
    rim = float(np.percentile(np.concatenate([gy.ravel(), gx.ravel()]), 95))
    band_rows = np.concatenate([inner[: max(1, inner.shape[0] // 4)], inner[-max(1, inner.shape[0] // 4):]])
    bins = max(1, int(8 * k))
    cols = band_rows.mean(axis=0)
    means = [cols[i:i + bins].mean() for i in range(0, len(cols) - bins + 1, bins)]
    band = float(max((abs(b - a) for a, b in zip(means, means[1:])), default=0))
    return {"tint": round(tint, 1), "rim": round(rim, 1), "band": round(band, 1)}


def geometry_key(config, probe):
    return f"{label(config)}|{probe}"


def compare_chips(old_img, new_img, shapes, k):
    findings, metrics = [], {}
    panel = shapes.get("panel")
    if not panel:
        return metrics, [("chips at rest", "the port drew no command bar for this key")]
    px = lambda b: tuple(v * k for v in b)
    x0, y0, x1, y1 = [int(v) for v in px(panel)]
    from PIL import ImageChops
    placed = ImageChops.difference(old_img.crop((x0, y0, x1, y1)), new_img.crop((x0, y0, x1, y1))).convert("L").histogram()
    placed = sum(i * n for i, n in enumerate(placed)) / max(1, sum(placed))
    metrics["panel_diff"] = round(placed, 1)
    if placed > 30:
        return metrics, [("command bar placement", f"the old app's command bar is not where the port draws it ({panel}); mean difference {placed:.0f}")]
    old_rims = [chip_metrics(old_img, px(shapes[n]), k) for n in ("open-a-tab-or-file", "go") if shapes.get(n)]
    new_rims = [chip_metrics(new_img, px(shapes[n]), k) for n in ("open-a-tab-or-file", "go") if shapes.get(n)]
    if old_rims and all(m and m["rim"] < 3 for m in old_rims) and any(m and m["rim"] > 8 for m in new_rims):
        return metrics, [("command bar placement", f"the old app draws no chips where the port's command bar puts them ({panel})")]
    for name in ("open-a-tab-or-file", "mic", "go"):
        box = shapes.get(name)
        if not box:
            continue
        om, nm = chip_metrics(old_img, px(box), k), chip_metrics(new_img, px(box), k)
        metrics[name] = {"old": om, "new": nm}
        if not om or not nm:
            continue
        if abs(nm["tint"] - om["tint"]) > CHIP_TOLERANCE["tint"]:
            findings.append(("chip tint", f"{name}: the port's fill sits {nm['tint']:+.0f} levels from the panel, the old app's {om['tint']:+.0f}"))
        lo, hi = CHIP_TOLERANCE["rim"]
        ratio = (nm["rim"] + 1) / (om["rim"] + 1)
        if not lo <= ratio <= hi:
            findings.append(("chip rim", f"{name}: the port's rim edge strength is {ratio:.2f}x the old app's ({nm['rim']:.0f} vs {om['rim']:.0f})"))
        if nm["band"] > CHIP_TOLERANCE["band"] and nm["band"] > om["band"] * 1.8:
            findings.append(("chip band", f"{name}: a {nm['band']:.0f}-level step runs across the port's chip (old {om['band']:.0f}), a half-lit band"))
    return metrics, findings


def under_panel(old_img, new_img, new_panel, k):
    from PIL import ImageChops
    left, top, right, bottom = new_panel
    box = (left, bottom + int(8 * k), right, min(new_img.size[1], bottom + int(220 * k)))
    if box[3] <= box[1]:
        return None
    hist = ImageChops.difference(old_img.crop(box), new_img.crop(box)).convert("L").histogram()
    return sum(i * n for i, n in enumerate(hist)) / max(1, sum(hist))


def compare(old_path, new_path, config, probe, pair_path, geometry):
    from PIL import Image, ImageChops
    old = Image.open(old_path).convert("RGB")
    new = Image.open(new_path).convert("RGB")
    if new.size != old.size:
        new = new.resize(old.size)
    k = old.size[0] / FRAME[2]
    findings, metrics = [], {}
    if config["layout"] == "sidebar" and (probe == "reveal" or config["sidebar"] == "docked") and probe in ("rest", "reveal"):
        box = (int(16 * k), int(120 * k), int(180 * k), int(700 * k))
        so, sn = saturation(old, box), saturation(new, box)
        metrics["sidebar_saturation"] = [round(so, 3), round(sn, 3)]
        if so > 0.08 and sn < so * 0.5:
            findings.append(("sidebar see-through", f"the backdrop shows through the old sidebar (saturation {so:.2f}) but not the port's ({sn:.2f})"))
    shapes = geometry.get(geometry_key(config, probe)) if probe.startswith("cmd-") else None
    if shapes:
        chip_m, chip_f = compare_chips(old, new, shapes, k)
        metrics["chips"] = chip_m
        findings += chip_f
        if shapes.get("panel"):
            new_panel = [int(v * k) for v in shapes["panel"]]
            extra = under_panel(old, new, new_panel, k)
            metrics["under_panel_diff"] = extra
            if extra is not None and extra > 18:
                findings.append(("one search box", f"the port draws something under the command bar that the old app does not (mean difference {extra:.0f})"))
    diff = ImageChops.difference(old, new).convert("L")
    heat = diff.point(lambda v: min(255, v * 4)).convert("RGB")
    pair = Image.new("RGB", (old.size[0] * 3, old.size[1]), "white")
    pair.paste(old, (0, 0))
    pair.paste(new, (old.size[0], 0))
    pair.paste(heat, (old.size[0] * 2, 0))
    pair.thumbnail((3600, 1200))
    pair.save(pair_path)
    return metrics, findings


def burst(session, folder, name, gesture, count=6, every=0.3):
    shots = []
    worker = gesture()
    for i in range(count):
        out = os.path.join(folder, f"{name}-{session.tag}-{i}.png")
        if session.shoot(out):
            shots.append(out)
        time.sleep(every)
    if worker:
        worker.wait(timeout=20)
    return shots


def triage_gesture(session, kind):
    k = session.px or 1.0
    wid, pid = session.wid, session.pid
    if kind == "hold":
        return lambda: subprocess.Popen([CUA, "drag", json.dumps({"pid": pid, "window_id": wid, "from_x": 90 * k, "from_y": session.rows[5], "to_x": 90 * k, "to_y": session.rows[1], "duration_ms": 3000, "steps": 90, "delivery_mode": "foreground"})], stdout=subprocess.DEVNULL)
    if kind == "scroll":
        return lambda: subprocess.Popen([CUA, "scroll", json.dumps({"pid": pid, "window_id": wid, "x": 90 * k, "y": 400 * k, "direction": "down", "amount": 8})], stdout=subprocess.DEVNULL)
    if kind == "pin":
        return lambda: subprocess.Popen([CUA, "hotkey", json.dumps({"pid": pid, "window_id": wid, "keys": ["option", "shift", "cmd", "d"], "delivery_mode": "foreground"})], stdout=subprocess.DEVNULL)
    if kind == "newtab":
        return lambda: subprocess.Popen([CUA, "hotkey", json.dumps({"pid": pid, "window_id": wid, "keys": ["cmd", "t"], "delivery_mode": "foreground"})], stdout=subprocess.DEVNULL)
    if kind == "zoom":
        return lambda: subprocess.Popen([CUA, "hotkey", json.dumps({"pid": pid, "window_id": wid, "keys": ["cmd", "="], "delivery_mode": "foreground"})], stdout=subprocess.DEVNULL)
    if kind == "strip-drag":
        return lambda: subprocess.Popen([CUA, "drag", json.dumps({"pid": pid, "window_id": wid, "from_x": session.chip_x, "from_y": 12 * k, "to_x": session.chip_x + 260 * k, "to_y": 12 * k, "duration_ms": 1500, "steps": 45, "delivery_mode": "foreground"})], stdout=subprocess.DEVNULL)
    raise ValueError(kind)


def sheet(paths_old, paths_new, out):
    from PIL import Image
    if not paths_old or not paths_new:
        return None
    first = Image.open(paths_old[0])
    w, h = first.size
    n = max(len(paths_old), len(paths_new))
    canvas = Image.new("RGB", (w * n, h * 2), "white")
    for row, paths in enumerate((paths_old, paths_new)):
        for i, p in enumerate(paths):
            canvas.paste(Image.open(p).convert("RGB").resize((w, h)), (i * w, row * h))
    canvas.thumbnail((4800, 1400))
    canvas.save(out)
    return out


def run_triage(a, configs_out, geometry):
    report = {}
    for name, config, kind in TRIAGE:
        config = dict(config)
        folder = os.path.join(a.out, "triage", name.replace(" ", "-").replace(",", ""))
        os.makedirs(folder, exist_ok=True)
        shots = {}
        for app, tag in ((a.old, "old"), (a.new, "new")):
            session = Session(app, tag, a.seed_from, config, a.backdrop)
            try:
                session.away()
                rest = os.path.join(folder, f"rest-{tag}.png")
                session.shoot(rest)
                from PIL import Image
                img = Image.open(rest)
                k = session.px
                rows = (geometry.get(f"{label(config)}|folds") or {}).get("tab_rows") or {}
                session.rows = [(rows.get(f"tab-w97-{i}") or [0, 0])[1] * k for i in range(12)]
                session.chip_x = 0
                if kind == "strip-drag":
                    session.chip_x = 330 * k
                shots[tag] = burst(session, folder, kind, triage_gesture(session, kind))
            finally:
                session.close()
        report[name] = {"config": config, "sheet": sheet(shots.get("old", []), shots.get("new", []), os.path.join(folder, "burst.png"))}
        print(f"TRIAGE\t{name}\t{report[name]['sheet']}", flush=True)
    with open(os.path.join(a.out, "triage.json"), "w") as f:
        json.dump(report, f, indent=1)


CHIP_CHECKS = ("chip tint", "chip rim", "chip band", "command bar placement")


def chip_rows(report):
    rows = set()
    for entry in report.values():
        for probe, result in entry.get("probes", {}).items():
            for check, what in result.get("findings", []):
                if check in CHIP_CHECKS:
                    rows.add((entry["config"], probe, check, what.split(":")[0] if check != "command bar placement" else ""))
    return rows


def port_sha(app):
    exe_dir = os.path.join(os.path.realpath(app), "Contents", "MacOS")
    exe = os.path.join(exe_dir, sorted(os.listdir(exe_dir))[0])
    digest = hashlib.sha256()
    with open(exe, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def chip_gate(a, report, ran):
    rows = {r for r in chip_rows(report) if r[0] in ran}
    if a.write_chip_baseline:
        with open(a.write_chip_baseline, "w") as f:
            json.dump({"build_note": a.build_note, "port_sha256": port_sha(a.new), "rows": sorted(rows)}, f, indent=1)
        print(f"CHIPBASELINE\twrote {len(rows)} row(s)\t{a.write_chip_baseline}", flush=True)
        return 0
    if not a.chip_baseline:
        return 0
    base = json.load(open(a.chip_baseline))
    known = {tuple(r) for r in base["rows"] if r[0] in ran}
    new, gone = rows - known, known - rows
    for r in sorted(new):
        print(f"LIVE\tnew chip row\t{' | '.join(r)}", flush=True)
    for r in sorted(gone):
        print(f"LIVE\tchip row no longer shows\t{' | '.join(r)}", flush=True)
    if base.get("port_sha256") == port_sha(a.new):
        print("LIVE\tnote\tthe chip baseline was written from this same port binary", flush=True)
    return 1 if new or gone else 0


def main():
    ap = argparse.ArgumentParser(usage=__doc__)
    ap.add_argument("--old")
    ap.add_argument("--new")
    ap.add_argument("--out", default="/tmp/config-matrix-live")
    ap.add_argument("--seed-from", default=None)
    ap.add_argument("--only", default=None)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--triage", action="store_true")
    ap.add_argument("--no-timing", action="store_true")
    ap.add_argument("--backdrop", default=os.path.join(HERE, "backdrop"))
    ap.add_argument("--geometry", default=os.path.join(HERE, "geometry.json"))
    ap.add_argument("--chip-baseline", default=None)
    ap.add_argument("--write-geometry-seeds", default=None)
    ap.add_argument("--write-chip-baseline", default=None)
    ap.add_argument("--build-note", default=None)
    a = ap.parse_args()
    configs = pairwise([len(v) for _, v in AXES])
    if a.write_geometry_seeds:
        wanted = {}
        for config, triage in [(c, False) for c in configs] + [(dict(c), True) for _, c, _ in TRIAGE]:
            probes, folds = geometry_needs(config, triage)
            entry = wanted.setdefault(label(config), {"label": label(config), "config": config, "probes": [], "folds": False})
            entry["probes"] += [p for p in probes if p not in entry["probes"]]
            entry["folds"] = entry["folds"] or folds
        for entry in wanted.values():
            folder = os.path.join(a.write_geometry_seeds, slug(entry["config"]))
            seed(folder, a.seed_from, entry["config"])
            with open(os.path.join(folder, "config.json"), "w") as f:
                json.dump(entry, f)
        return 0
    if a.write_chip_baseline and not a.build_note:
        ap.error("--write-chip-baseline needs --build-note naming a port build with w96's chip-glass fixes")
    if a.list:
        for i, c in enumerate(configs):
            print(i, label(c))
        return 0
    if not os.path.exists(a.backdrop):
        subprocess.run(["swiftc", "-O", "-o", a.backdrop, os.path.join(HERE, "backdrop.swift")], check=True)
    os.makedirs(a.out, exist_ok=True)
    if not os.path.exists(a.geometry):
        ap.error(f"no command-bar geometry at {a.geometry}; run the dump (config-matrix --live does it)")
    geometry = json.load(open(a.geometry))
    chosen = [dict(c) for _, c, _ in TRIAGE] if a.triage else [configs[int(v)] for v in a.only.split(",")] if a.only else configs
    missing = missing_geometry(geometry, chosen, a.triage)
    if missing:
        ap.error("the geometry has no entry for exactly these settings: " + "; ".join(missing))
    server = pages(os.path.join(a.out, "pages"))
    try:
        if a.triage:
            run_triage(a, configs, geometry)
            return 0
        pick = [int(v) for v in a.only.split(",")] if a.only else range(len(configs))
        report_path = os.path.join(a.out, "findings.json")
        report = json.load(open(report_path)) if os.path.exists(report_path) else {}
        undriven = []
        for i in pick:
            config = configs[i]
            folder = os.path.join(a.out, f"{i:02d}-{slug(config)}")
            os.makedirs(folder, exist_ok=True)
            runs = {}
            for app, tag in ((a.old, "old"), (a.new, "new")):
                session = Session(app, tag, a.seed_from, config, a.backdrop)
                try:
                    runs[tag] = drive(session, folder)
                finally:
                    session.close()
            old, new = runs["old"], runs["new"]
            entry = {"config": label(config), "probes": {}}
            for probe in sorted(set(old) & set(new)):
                metrics, found = compare(old[probe], new[probe], config, probe, os.path.join(folder, f"{probe}-pair.png"), geometry)
                entry["probes"][probe] = {"metrics": metrics, "findings": found, "pair": os.path.join(folder, f"{probe}-pair.png")}
                for check, what in found:
                    print(f"LIVE\t{probe}\t{check}\t{label(config)}\t{what}", flush=True)
            entry["missing"] = sorted(set(old) ^ set(new))
            if not a.no_timing and config["layout"] == "sidebar" and config["sidebar"] == "docked":
                timing = time_folds(a.new, a.seed_from, config, a.backdrop, folder, geometry)
                entry["fold_timing"] = timing
                for fold in timing.get("folds", []):
                    if not fold.get("app_frontmost"):
                        what = f"{fold['name']}: the port was not frontmost (pid {fold.get('frontmost_pid')} was), so GPUI's inactive-window throttle applies; not timed"
                        print(f"LIVE\tfolds\tfold not driven\t{label(config)}\t{what}", flush=True)
                        fold["valid"] = False
                        undriven.append(what)
                        continue
                    if fold.get("frames", 0) < MIN_FOLD_FRAMES:
                        what = f"{fold['name']}: only {fold.get('frames', 0)} frame(s) drew after the click, so it did not fold or unfold anything; not timed"
                        print(f"LIVE\tfolds\tfold not driven\t{label(config)}\t{what}", flush=True)
                        fold["valid"] = False
                        undriven.append(what)
                        continue
                    fold["valid"] = True
                    if fold.get("worst_gap_ms", 0) > 2 * FRAME_BUDGET_MS or fold.get("worst_draw_ms", 0) > FRAME_BUDGET_MS:
                        what = f"{fold['name']}: worst frame gap {fold['worst_gap_ms']} ms, worst draw {fold['worst_draw_ms']} ms over {fold['frames']} frames"
                        entry["probes"].setdefault("folds", {"findings": []})["findings"].append(("fold frame time", what))
                        print(f"LIVE\tfolds\tfold frame time\t{label(config)}\t{what}", flush=True)
                if timing.get("error"):
                    print(f"LIVE\tfolds\tharness\t{label(config)}\t{timing['error']}", flush=True)
            report[str(i)] = entry
            with open(report_path, "w") as f:
                json.dump(report, f, indent=1)
            print(f"LIVEDONE\t{i}\t{label(config)}\t{folder}", flush=True)
        gate = chip_gate(a, report, {label(configs[i]) for i in pick})
        return 1 if undriven else gate
    finally:
        server.terminate()


if __name__ == "__main__":
    sys.exit(main())

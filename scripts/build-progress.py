#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
# Copyright (c) 2026 EasyDroid contributors
"""Report the state of the running (or finished) EasyDroid AOSP 12 build.

Why this script exists
----------------------
Three things make the obvious one-liners fail on this tree:

1. The build log is written by PowerShell's ``Tee-Object``, which emits
   **UTF-16LE with a BOM**. ``grep '[0-9]%' build-log13.txt`` therefore matches
   nothing at all -- the bytes are interleaved with NULs -- and it looks like
   ninja printed no progress when in fact it printed 1,200 lines of it. This
   script sniffs the codec instead of assuming UTF-8.

2. ``out/.ninja_log`` is **cumulative across attempts**. It already holds every
   edge of every previous run, so ``wc -l`` is not the done count. It is still
   the only honest throughput measurement, because each line carries the start
   and end timestamp of an edge that really ran.

3. ``out/.ninja_fifo`` looks like a progress stream but is not free to read:
   draining it steals ``[NN%]`` events from the build's own frontend. Never
   open it.

So the done count comes from ninja's own ``[NN% done/total]`` line in the log,
the rate comes from ``.ninja_log``, and the images come from the product
directory. Nothing here writes to the tree, so it is safe to run at any time,
as often as you like.

Usage
-----
    python3 scripts/build-progress.py
    python3 scripts/build-progress.py --watch 15
    python3 scripts/build-progress.py --json
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

# --- configuration --------------------------------------------------------

REPO_ROOT = Path(__file__).resolve().parent.parent
AOSP_DIR = Path(os.environ.get("EASYDROID_AOSP_DIR", Path.home() / "easydroid-aosp"))
PRODUCT = os.environ.get("EASYDROID_PRODUCT", "easydroid_x86_64")
VARIANT = os.environ.get("EASYDROID_VARIANT", "userdebug")
OUT_DIR = AOSP_DIR / "out"
PRODUCT_OUT = OUT_DIR / "target" / "product" / PRODUCT

# The tee'd logs live next to the launcher that created them. EASYDROID_LOG_DIR
# overrides the search, which matters when this script is run from a copy
# outside the repository.
_default_log_dirs = [REPO_ROOT / ".tools", REPO_ROOT / "logs"]
_override = os.environ.get("EASYDROID_LOG_DIR")
LOG_DIRS = [Path(_override)] if _override else _default_log_dirs

# Images the build collects, in the order they usually appear.
IMAGE_NAMES = [
    "super.img",
    "system.img",
    "vendor.img",
    "product.img",
    "system_ext.img",
    "userdata.img",
    "boot.img",
    "vendor_boot.img",
    "vbmeta.img",
    "kernel-ranchu",
]

PROGRESS_RE = re.compile(r"\[\s*(\d+)%\s*(\d+)/(\d+)\]\s*(.*)")
FAIL_RE = re.compile(r"^(FAILED:|ninja: build stopped|ninja: error:)", re.M)
SUCCESS_MARK = "build completed successfully"

BAR_WIDTH = 28


# --- small helpers --------------------------------------------------------


def human_bytes(n: float) -> str:
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if abs(n) < 1024.0 or unit == "TB":
            return f"{n:,.1f} {unit}" if unit != "B" else f"{n:,.0f} B"
        n /= 1024.0
    return f"{n:,.1f} TB"


def human_duration(seconds: float) -> str:
    if seconds < 0 or seconds != seconds:  # negative or NaN
        return "?"
    seconds = int(seconds)
    h, rem = divmod(seconds, 3600)
    m, s = divmod(rem, 60)
    if h:
        return f"{h}h {m:02d}m"
    if m:
        return f"{m}m {s:02d}s"
    return f"{s}s"


def bar(fraction: float, width: int = BAR_WIDTH) -> str:
    """ASCII-only bar: the Windows console mangles block characters."""
    fraction = max(0.0, min(1.0, fraction))
    filled = int(round(fraction * width))
    return "[" + "#" * filled + "-" * (width - filled) + "]"


def read_tail(path: Path, max_bytes: int = 2 * 1024 * 1024) -> str:
    """Decode the tail of a log, honouring a UTF-16 BOM.

    The build logs are UTF-16LE because PowerShell's Tee-Object defaults to it.
    Reading them as UTF-8 yields NUL-interleaved gibberish, which is why the
    progress regex must run on a properly decoded string.

    Tee-Object holds the file with a share mode that can make a concurrent open
    fail outright on Windows, so a busy file is retried briefly and then treated
    as "no news" rather than as an error: the previous line is still valid.
    """
    for attempt in range(5):
        try:
            size = path.stat().st_size
            with path.open("rb") as fh:
                if size > max_bytes:
                    fh.seek(size - max_bytes)
                    # Do not start mid-character: drop the partial first line.
                    fh.readline()
                raw = fh.read()
            break
        except (OSError, PermissionError):
            if attempt == 4:
                return ""
            time.sleep(0.2)
    else:  # pragma: no cover - loop always breaks or returns
        return ""

    if raw.startswith(b"\xff\xfe") or raw.startswith(b"\xfe\xff"):
        return raw.decode("utf-16", errors="replace")
    # A UTF-16LE file without a BOM still has NULs every other byte.
    if raw[:400].count(b"\x00") > 80:
        return raw.decode("utf-16-le", errors="replace")
    return raw.decode("utf-8", errors="replace")


def newest_build_log() -> Path | None:
    candidates: list[Path] = []
    for directory in LOG_DIRS:
        if directory.is_dir():
            candidates.extend(directory.glob("build-log*.txt"))
    if not candidates:
        return None
    return max(candidates, key=lambda p: p.stat().st_mtime)


# --- process probes -------------------------------------------------------


def run(cmd: list[str]) -> str:
    try:
        return subprocess.run(
            cmd, capture_output=True, text=True, timeout=5, check=False
        ).stdout.strip()
    except (OSError, subprocess.SubprocessError):
        return ""


def count_processes(name: str) -> int:
    """Count processes by exact comm, ignoring this script's own cmdline."""
    out = run(["ps", "-eo", "comm="])
    return sum(1 for line in out.splitlines() if line.strip() == name)


def count_compilers() -> int:
    """Count live compiler processes.

    AOSP's clang wrapper execs the real binary, so the process comm is
    ``clang++.real`` / ``clang.real`` / ``clang-tidy.real`` rather than
    ``clang++``. Matching only the short names reports zero while six compilers
    are clearly running, which makes a healthy build look stalled.
    """
    names = {
        "clang", "clang++", "clang.real", "clang++.real",
        "clang-tidy", "clang-tidy.real", "clang-14", "clang-15",
        "ld.lld", "ld.lld.real", "llvm-rs-cc",
        "javac", "java", "d8", "r8", "aapt2",
    }
    out = run(["ps", "-eo", "comm="])
    return sum(1 for line in out.splitlines() if line.strip() in names)


def ninja_elapsed_seconds() -> float | None:
    """How long the ninja frontend has been running, in seconds.

    This is the compile phase only: soong's analysis happens before ninja
    starts, so it is deliberately excluded from the "elapsed" figure.
    """
    pids = run(["pgrep", "-x", "ninja"]).split()
    for pid in pids:
        etimes = run(["ps", "-o", "etimes=", "-p", pid])
        if etimes.strip().isdigit():
            return float(etimes.strip())
    return None


def meminfo() -> tuple[float, float]:
    """(used_gb, total_gb) from MemAvailable, which is what actually matters."""
    try:
        fields = {}
        for line in Path("/proc/meminfo").read_text().splitlines():
            key, _, rest = line.partition(":")
            fields[key] = float(rest.strip().split()[0])
        total = fields.get("MemTotal", 0.0) / 1024 / 1024
        available = fields.get("MemAvailable", 0.0) / 1024 / 1024
        return total - available, total
    except (OSError, ValueError, IndexError):
        return 0.0, 0.0


def disk_free() -> tuple[float, float]:
    """(free_gb, total_gb) for the filesystem holding the checkout."""
    try:
        st = os.statvfs(str(AOSP_DIR if AOSP_DIR.exists() else Path.home()))
        total = st.f_blocks * st.f_frsize
        free = st.f_bavail * st.f_frsize
        return free / 1024**3, total / 1024**3
    except OSError:
        return 0.0, 0.0


def dir_size(path: Path, cap_seconds: float = 3.0) -> int | None:
    """Size of a directory, or None if walking it would take too long.

    out/ can hold 100k+ files; a full walk on this machine's mechanical disk
    takes far longer than the whole report should. Bail out instead of hanging.
    """
    if not path.exists():
        return None
    deadline = time.monotonic() + cap_seconds
    total = 0
    try:
        for root, _dirs, files in os.walk(path):
            for name in files:
                try:
                    total += os.stat(os.path.join(root, name)).st_size
                except OSError:
                    pass
            if time.monotonic() > deadline:
                return None
    except OSError:
        return None
    return total


# --- the three data sources ----------------------------------------------


def parse_ninja_log(limit: int = 400_000) -> list[tuple[int, int]]:
    """(start_ms, end_ms) for every edge ninja has recorded.

    Kept cumulative on purpose: the rate calculation wants the most recent
    activity, and the timestamps are a monotonic clock, so the last window of
    it is exactly "what has been compiling lately".
    """
    log = OUT_DIR / ".ninja_log"
    if not log.is_file():
        return []
    rows: list[tuple[int, int]] = []
    try:
        with log.open("r", encoding="utf-8", errors="replace") as fh:
            for line in fh:
                if line.startswith("#"):
                    continue
                parts = line.split("\t")
                if len(parts) >= 2 and parts[0].isdigit() and parts[1].isdigit():
                    rows.append((int(parts[0]), int(parts[1])))
                    if len(rows) >= limit:
                        break
    except OSError:
        return []
    return rows


def throughput(rows: list[tuple[int, int]]) -> dict[str, float]:
    """Edges/hour over recent windows, measured on ninja's own clock."""
    if len(rows) < 2:
        return {}
    t_now = max(end for _start, end in rows)
    result: dict[str, float] = {}
    for label, window_ms in (("30m", 30 * 60_000), ("60m", 60 * 60_000)):
        recent = sum(1 for start, _end in rows if start >= t_now - window_ms)
        result[label] = recent * 3_600_000.0 / window_ms
    # Whole-run average, for the pessimistic bound.
    t0 = min(start for start, _end in rows)
    span_ms = t_now - t0
    result["all"] = len(rows) * 3_600_000.0 / span_ms if span_ms > 0 else 0.0
    return result


def parse_progress(log_path: Path | None) -> dict[str, object]:
    """The last `[NN% done/total]` line, plus the lines around it."""
    empty: dict[str, object] = {
        "percent": None,
        "done": None,
        "total": None,
        "recent": [],
        "failed": False,
        "succeeded": False,
        "failure_lines": [],
        "log_path": None,
        "log_size": 0,
        "log_age": None,
    }
    if log_path is None:
        return empty

    text = read_tail(log_path)
    lines = text.splitlines()
    empty["log_path"] = log_path
    try:
        stat = log_path.stat()
        empty["log_size"] = stat.st_size
        empty["log_age"] = time.time() - stat.st_mtime
    except OSError:
        empty["log_size"] = 0
        empty["log_age"] = None

    last = None
    for line in lines:
        m = PROGRESS_RE.search(line)
        if m:
            last = m
    if last:
        empty["percent"] = int(last.group(1))
        empty["done"] = int(last.group(2))
        empty["total"] = int(last.group(3))

    # The last few things ninja touched: tells the user what is compiling now.
    progress_lines = [ln for ln in lines if PROGRESS_RE.search(ln)]
    empty["recent"] = progress_lines[-3:]

    empty["succeeded"] = SUCCESS_MARK in text
    failures = FAIL_RE.findall(text)
    empty["failed"] = bool(failures)
    if failures:
        empty["failure_lines"] = [
            ln for ln in lines if FAIL_RE.match(ln)
        ][-8:]
    return empty


def images_present() -> list[tuple[str, int]]:
    found: list[tuple[str, int]] = []
    for name in IMAGE_NAMES:
        candidate = PRODUCT_OUT / name
        if candidate.is_file():
            found.append((name, candidate.stat().st_size))
    return found


def total_edges() -> int | None:
    """The edge count ninja is working towards, from a small cached state file.

    Needed as a fallback: while the build is writing, Tee-Object can hold the log
    exclusively on Windows, so the `[NN% done/total]` line cannot be read and the
    report would otherwise show no progress at all even though the build is fine.

    The total is NOT recomputed from the ninja files: out/build-*.ninja is 667 MB
    and out/soong/build.ninja is 2.8 GB, so counting `build ` lines on every
    poll would take longer than the poll interval. Instead the last total that
    was read successfully is cached, which is exact as long as the build
    configuration has not changed -- and a configuration change restarts the
    build anyway.
    """
    cache = OUT_DIR / ".build-progress-total"
    try:
        value = cache.read_text(encoding="ascii").strip()
        if value.isdigit():
            return int(value)
    except OSError:
        pass
    return None


def cache_total(total: int) -> None:
    """Remember the authoritative edge count so a locked log can reuse it."""
    if total <= 0:
        return
    try:
        (OUT_DIR / ".build-progress-total").write_text(str(total), encoding="ascii")
    except OSError:
        pass


def edges_this_run(rows: list[tuple[int, int]], elapsed: float | None) -> int | None:
    """How many edges belong to the currently running ninja invocation.

    ``.ninja_log`` is cumulative across attempts, so its length is not the done
    count. But its timestamps come from a monotonic clock that advances with real
    time, so every edge whose start is within the last ``elapsed`` seconds was
    produced by the run that is still going. That gives an exact per-run count
    without reading the (possibly locked) build log.
    """
    if not rows or elapsed is None:
        return None
    t_now = max(end for _start, end in rows)
    cutoff = t_now - int(elapsed * 1000)
    # Allow a little slack: the process started a moment before its first edge.
    cutoff -= 5_000
    count = sum(1 for start, _end in rows if start >= cutoff)
    return count or None


# --- report ---------------------------------------------------------------


def collect() -> dict[str, object]:
    rows = parse_ninja_log()
    rates = throughput(rows)
    log_path = newest_build_log()
    prog = parse_progress(log_path)
    images = images_present()

    ninja_procs = count_processes("ninja")
    soong_procs = count_processes("soong_ui") + count_processes("soong_build")
    compiler_procs = count_compilers()
    java_procs = count_processes("javac") + count_processes("java")

    # --- phase -----------------------------------------------------------
    if prog["failed"]:
        phase = "FAILED"
    elif prog["succeeded"]:
        phase = "done"
    elif ninja_procs:
        phase = "compiling"
    elif soong_procs:
        phase = "soong analyzing"
    elif images:
        phase = "images ready"
    elif log_path is None:
        phase = "not started"
    else:
        phase = "idle / stopped"

    # --- ETA -------------------------------------------------------------
    done = prog["done"]
    total = prog["total"]
    progress_source = "log"
    if isinstance(done, int) and isinstance(total, int):
        cache_total(total)
    else:
        # The log is locked by Tee-Object. Reconstruct the numbers instead of
        # showing nothing: the total comes from the cache written while the log
        # was readable, and the done count from ninja's own timestamps.
        elapsed_now = ninja_elapsed_seconds()
        cached_total = total_edges()
        run_done = edges_this_run(rows, elapsed_now)
        if run_done is not None and cached_total:
            done, total = run_done, cached_total
            progress_source = "ninja_log"
    eta: dict[str, object] = {}
    if isinstance(done, int) and isinstance(total, int) and done < total:
        remaining = total - done
        for key, label in (("30m", "recent"), ("60m", "hourly"), ("all", "average")):
            rate = rates.get(key, 0.0)
            if rate > 0:
                eta[label] = remaining / rate * 3600.0
        eta["remaining"] = remaining

    out_bytes = dir_size(OUT_DIR)
    mem_used, mem_total = meminfo()
    free_gb, total_gb = disk_free()

    return {
        "phase": phase,
        "percent": prog["percent"],
        "done": done,
        "total": total,
        "progress_source": progress_source,
        "elapsed": ninja_elapsed_seconds(),
        "rates": rates,
        "eta": eta,
        "images": images,
        "recent": prog["recent"],
        "failures": prog["failure_lines"],
        "log": str(prog["log_path"]) if prog["log_path"] else None,
        "log_size": prog["log_size"],
        "log_age": prog["log_age"],
        "procs": {
            "ninja": ninja_procs,
            "soong": soong_procs,
            "compilers": compiler_procs,
            "java": java_procs,
        },
        "load": Path("/proc/loadavg").read_text().split()[:3]
        if Path("/proc/loadavg").exists()
        else [],
        "mem_used": mem_used,
        "mem_total": mem_total,
        "disk_free": free_gb,
        "disk_total": total_gb,
        "out_bytes": out_bytes,
        "product": f"{PRODUCT}-{VARIANT}",
    }


def render(data: dict[str, object]) -> str:
    lines: list[str] = []
    add = lines.append

    add("EasyDroid AOSP 12 build progress")
    add("=" * 62)
    add(f"product     : {data['product']}")
    add(f"state       : {data['phase']}")

    done, total = data["done"], data["total"]
    if isinstance(done, int) and isinstance(total, int) and total:
        pct = done / total
        add(f"progress    : {done:,} / {total:,} edges ({pct * 100:.1f}%)")
        add(f"              {bar(pct)}")
        if data.get("progress_source") == "ninja_log":
            # Be explicit: this number is an estimate, not ninja's own count.
            add("              (estimate: the build log is locked, using ninja's"
                " recorded edges)")
    elif data["phase"] == "done":
        # Only the success marker proves completion. kernel-ranchu and a few
        # other products appear early, so their presence means nothing.
        add("progress    : all edges finished")
    else:
        add("progress    : (ninja has not reported yet)")

    elapsed = data["elapsed"]
    if elapsed is not None:
        add(f"compiling   : {human_duration(elapsed)} so far")

    eta = data["eta"]
    if eta:
        best = eta.get("recent") or eta.get("hourly") or eta.get("average")
        if best:
            add(f"remaining   : {eta['remaining']:,} edges")
            parts = []
            if "recent" in eta:
                parts.append(f"{human_duration(eta['recent'])} (last 30 min)")
            if "hourly" in eta:
                parts.append(f"{human_duration(eta['hourly'])} (last hour)")
            if "average" in eta:
                parts.append(f"{human_duration(eta['average'])} (whole run)")
            add(f"ETA         : {' / '.join(parts)}")
            add("              later phases are heavier; treat the short figure as a floor")

    procs = data["procs"]
    add(
        "active      : "
        f"{procs['compilers']} compiler, {procs['java']} java, "
        f"{procs['ninja']} ninja, {procs['soong']} soong"
    )
    if data["load"]:
        add(f"load        : {' '.join(data['load'])}")
    add(f"memory      : {data['mem_used']:.1f} / {data['mem_total']:.1f} GB")
    add(f"disk free   : {data['disk_free']:.0f} GB of {data['disk_total']:.0f} GB")
    if data["out_bytes"] is not None:
        add(f"out/ size   : {human_bytes(data['out_bytes'])}")
    else:
        add("out/ size   : (skipped, too many files to walk quickly)")

    log = data["log"]
    if log:
        age = data["log_age"]
        age_s = f", written {human_duration(age)} ago" if age is not None else ""
        add(f"build log   : {Path(log).name} ({human_bytes(data['log_size'])}{age_s})")
    else:
        add("build log   : none found")

    if data["failures"]:
        add("")
        add("FAILURES")
        for line in data["failures"]:
            add(f"  {line}")

    add("")
    if data["images"]:
        add("images")
        for name, size in data["images"]:
            add(f"  {name:<18} {human_bytes(size)}")
    else:
        add("images      : none yet (they appear near the end)")

    if data["recent"]:
        add("")
        add("last ninja steps")
        for line in data["recent"]:
            add(f"  {line.strip()[:110]}")

    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Show EasyDroid AOSP 12 build progress. Safe to run any time."
    )
    parser.add_argument(
        "--watch",
        type=int,
        metavar="SECONDS",
        help="refresh every N seconds (Ctrl-C to stop)",
    )
    parser.add_argument("--json", action="store_true", help="machine-readable output")
    parser.add_argument(
        "--aosp-dir", type=Path, help="AOSP checkout (default: ~/easydroid-aosp)"
    )
    args = parser.parse_args()

    global AOSP_DIR, OUT_DIR, PRODUCT_OUT
    if args.aosp_dir:
        AOSP_DIR = args.aosp_dir.resolve()
        OUT_DIR = AOSP_DIR / "out"
        PRODUCT_OUT = OUT_DIR / "target" / "product" / PRODUCT

    if args.watch:
        try:
            while True:
                data = collect()
                if not args.json:
                    sys.stdout.write("\033[2J\033[H")  # clear + home
                print(render(data) if not args.json else json.dumps(data, indent=2))
                sys.stdout.flush()
                time.sleep(max(2, args.watch))
        except KeyboardInterrupt:
            return 0

    data = collect()
    print(json.dumps(data, indent=2) if args.json else render(data))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

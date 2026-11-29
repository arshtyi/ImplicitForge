"""Collect data/frames.csv, data/run.json and CPU-rendered figures for Typst."""

import argparse
import csv
import datetime
import hashlib
import json
import os
import platform
import re
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from figures import FigureMetrics, generate

REPORT = Path(__file__).resolve().parent
ROOT = REPORT.parent
ENVIRONMENT_KEYS = (
    "RAYON_NUM_THREADS",
    "WGPU_BACKEND",
    "GALLIUM_DRIVER",
    "MESA_LOADER_DRIVER_OVERRIDE",
    "LIBGL_ALWAYS_SOFTWARE",
    "MESA_D3D12_DEFAULT_ADAPTER_NAME",
    "VK_DRIVER_FILES",
)


def cpu_model() -> str:
    if sys.platform.startswith("linux"):
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                return line.partition(":")[2].strip()
    if sys.platform == "darwin":
        result = subprocess.run(
            ["sysctl", "-n", "machdep.cpu.brand_string"],
            capture_output=True,
            text=True,
            check=False,
        )
        if result.returncode == 0 and result.stdout.strip():
            return result.stdout.strip()
    return platform.processor() or platform.machine()


def nearest(values: list[float], percentile: int) -> float:
    if not values:
        raise ValueError("Cannot compute a percentile without samples")
    ordered = sorted(values)
    return ordered[(len(ordered) * percentile + 99) // 100 - 1]


def collect(figure_metrics: FigureMetrics) -> None:
    data = REPORT / "data"
    data.mkdir(exist_ok=True)
    command = ["cargo", "run", "--locked", "--release", "--bin", "measure"]
    with TemporaryDirectory(dir=data) as temporary:
        staging = Path(temporary)
        frames = staging / "frames.csv"
        with frames.open("wb") as output:
            result = subprocess.run(
                command, cwd=ROOT, stdout=output, stderr=subprocess.PIPE, check=False
            )
        log = result.stderr.decode(errors="replace")
        if result.returncode:
            raise SystemExit(log)
        with frames.open(encoding="utf-8", newline="") as source:
            rows = list(csv.DictReader(source))
        counts = re.search(
            r"Rayon workers: (\d+)\. Timed frames per variant: (\d+)\.", log
        )
        adapter = re.search(r"^Compute adapter: (.+)$", log, re.MULTILINE)
        unavailable = re.search(r"^Compute unavailable: (.+)$", log, re.MULTILINE)
        if counts is None or not (adapter or unavailable):
            raise ValueError("Benchmark metadata is incomplete")
        workers, samples = map(int, counts.groups())
        full_modes = ["serial-full", "serial-pruned", "rayon-full", "rayon-pruned"]
        if adapter:
            full_modes.append("wgpu-full")
        required = {
            (case, mode, width, height)
            for case in ("few", "many", "sparse", "chain", "sculpture")
            for mode in full_modes
            for width, height in (("160", "96"),)
        }
        required.update(
            ("sculpture", "rayon-pruned", width, height)
            for width, height in (("40", "24"), ("80", "48"))
        )
        groups: dict[tuple[str, str, str, str], list[int]] = {
            key: [] for key in required
        }
        for row in rows:
            key = (row["case"], row["mode"], row["width"], row["height"])
            if key in groups:
                groups[key].append(int(row["sample"]))
        if any(sorted(ids) != list(range(samples)) for ids in groups.values()):
            raise ValueError("Incomplete benchmark sample set")

        tree = staging / "stamp-tree.csv"
        with tree.open("wb") as output:
            subprocess.run(
                command + ["--", "--stamp-tree"], cwd=ROOT, stdout=output, check=True
            )
        tree_lines = tree.read_text(encoding="utf-8").splitlines()
        if not tree_lines or not tree_lines[0].startswith("# scene="):
            raise ValueError("Missing stamp-tree fixture metadata")
        settings: dict[str, int | float | str] = {}
        for item in tree_lines[0].removeprefix("# ").split(";"):
            if "=" in item:
                key, value = item.split("=", 1)
                try:
                    numeric = float(value)
                except ValueError:
                    settings[key] = value
                else:
                    settings[key] = int(numeric) if numeric.is_integer() else numeric
        tree_rows = list(
            csv.DictReader(line for line in tree_lines if not line.startswith("#"))
        )
        tree_metrics: dict[str, dict[str, int | float | str]] = {"settings": settings}
        for variant in ("incremental", "regrouped"):
            variant_rows = [row for row in tree_rows if row["variant"] == variant]
            times = [float(row["ms"]) for row in variant_rows]
            if len(times) != 21:
                raise ValueError(
                    f"Expected 21 frames for {variant} stamp tree, received {len(times)}"
                )
            first = variant_rows[0]
            tree_metrics[variant] = {
                "n": len(times),
                "p50_ms": nearest(times, 50),
                "p95_ms": nearest(times, 95),
                "primitive_evals": int(first["primitive_evals"]),
                "ray_steps": int(first["ray_steps"]),
                "differing_pixels_max": max(
                    int(row["differing_pixels"]) for row in variant_rows
                ),
            }

        frame_metrics = {}
        frame_groups = {
            (case, mode, width)
            for case in ("few", "many", "sparse", "chain", "sculpture")
            for mode in full_modes
            for width in ("160",)
        }
        frame_groups.update(
            {("sculpture", "rayon-pruned", width) for width in ("40", "80")}
        )
        for case, mode, width in frame_groups:
            times = [
                float(row["ms"])
                for row in rows
                if row["case"] == case and row["mode"] == mode and row["width"] == width
            ]
            if len(times) != samples:
                raise ValueError(
                    f"Expected {samples} samples for {case}/{mode}/{width}, received {len(times)}"
                )
            frame_metrics[f"{case}/{mode}/{width}"] = {
                "n": len(times),
                "p50_ms": nearest(times, 50),
                "p95_ms": nearest(times, 95),
            }
        call_metrics = {}
        for row in rows:
            if row["width"] == "160" and row["primitive_evals"]:
                call_metrics.setdefault(
                    f"{row['case']}/{row['mode']}", int(row["primitive_evals"])
                )
        window_source = data / "window.json"
        window_run = (
            json.loads(window_source.read_text(encoding="utf-8"))
            if window_source.exists()
            else {
                "status": "unavailable",
                "reason": "window_latency.py has not run",
            }
        )
        metadata = {
            "captured_utc": datetime.datetime.now(datetime.UTC).isoformat(
                timespec="seconds"
            ),
            "system": platform.system(),
            "kernel": platform.release(),
            "arch": platform.machine(),
            "cpu": cpu_model(),
            "workers": workers,
            "samples": samples,
            "figures": figure_metrics,
            "primitive_evaluations": call_metrics,
            "adapter": adapter.group(1) if adapter else None,
            "unavailable": unavailable.group(1) if unavailable else None,
            "rustc": subprocess.check_output(["rustc", "-V"], text=True).strip(),
            "profile": "release",
            "command": " ".join(command),
            "environment": {
                key: os.environ[key] for key in ENVIRONMENT_KEYS if key in os.environ
            },
            "frames_sha256": hashlib.sha256(frames.read_bytes()).hexdigest(),
            "stamp_tree_sha256": hashlib.sha256(tree.read_bytes()).hexdigest(),
            "window_csv_sha256": window_run.get("csv_sha256"),
            "benchmark_metrics": {"frame": frame_metrics, "stamp_tree": tree_metrics},
            "window": window_run,
        }
        run_json = staging / "run.json"
        run_json.write_text(
            json.dumps(metadata, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )
        window_path = staging / "window.json"
        window_path.write_text(
            json.dumps(window_run, indent=2, ensure_ascii=False) + "\n",
            encoding="utf-8",
        )
        tree.replace(data / tree.name)
        frames.replace(data / frames.name)
        run_json.replace(data / run_json.name)
        window_path.replace(data / window_path.name)
        print(
            f"{len(rows)} samples, {workers} workers, {metadata['adapter'] or metadata['unavailable']}"
        )


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument(
        "--with-window-latency",
        action="store_true",
        help="also drive a visible X11 window (requires XTEST)",
    )
    args = cli.parse_args()
    if args.with_window_latency:
        subprocess.run(
            ["cargo", "build", "--release", "--locked", "--bin", "implicit-forge"],
            cwd=ROOT,
            check=True,
        )
        subprocess.run(
            [sys.executable, str(REPORT / "window_latency.py")], cwd=ROOT, check=True
        )
    collect(generate())

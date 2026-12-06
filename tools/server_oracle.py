#!/usr/bin/env python3
"""Differential oracle runner for the pinned V Rising dedicated server (Windows).

Runs VRisingServer.exe in an isolated external temp directory, verifies the pinned
GameAssembly.dll and global-metadata.dat SHA-256 hashes, waits for world startup
and N autosaves (AutoSave_0 .. AutoSave_{N-1}), and records a JSON report.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import time

PINNED_BUILD = "v1.1.13.0-r99712-b17"
PINNED_FILES = {
    "GameAssembly.dll": "41ba4eb27c53dd9dc1a3d3337a2c8550b8386421361792ee6ac159ef00ff0ac7",
    "VRisingServer_Data/il2cpp_data/Metadata/global-metadata.dat": "80ec821655b86d5a891c0268e3b10891de810535a099cbed8a45bfc647141bb5",
}
STARTUP_MARKER = "[Server] Startup Completed - Disabling Scene Loading Systems"


def sha256_file(path: Path) -> str:
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verify_pinned(server_dir: Path) -> None:
    for rel, expected in PINNED_FILES.items():
        p = server_dir / rel
        if not p.is_file():
            raise FileNotFoundError(f"Missing pinned server file: {p}")
        actual = sha256_file(p)
        if actual != expected:
            raise ValueError(
                f"SHA-256 mismatch for {rel}: expected {expected}, got {actual}"
            )


def parse_persistence_events(log_text: str) -> list[dict]:
    pattern = (
        r"PersistenceV2 - Finished Saving to '[^\n]*AutoSave_(\d+)\.save\.gz'\. "
        r"Total Persistent ChunkCount (\d+)\. Total Save Size: (\d+) "
        r"Total Uncompressed Save Size: (\d+)"
    )
    rows = []
    for m in re.findall(pattern, log_text):
        rows.append(
            {
                "autosave_index": int(m[0]),
                "persistent_chunks": int(m[1]),
                "compressed_bytes": int(m[2]),
                "uncompressed_bytes": int(m[3]),
            }
        )
    return rows


def run_oracle(
    server_dir: Path,
    work_dir: Path,
    stop_after_saves: int,
    duration: int,
    save_interval: int,
    port: int,
) -> dict:
    server_dir = server_dir.resolve(strict=True)
    work_dir = work_dir.resolve()
    if work_dir.exists():
        raise ValueError(f"work-dir already exists (must be fresh): {work_dir}")
    verify_pinned(server_dir)

    for p in (port, port + 1):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.bind(("127.0.0.1", p))

    work_dir.mkdir(parents=True)
    profile = work_dir / "profile"
    (profile / "Settings").mkdir(parents=True)
    settings = {
        "Name": "vrising-rs Oracle",
        "Address": "127.0.0.1",
        "Port": port,
        "QueryPort": port + 1,
        "MaxConnectedUsers": 1,
        "MaxConnectedAdmins": 1,
        "SaveName": "vrising-rs-oracle",
        "LanMode": True,
        "Secure": False,
        "ListOnSteam": False,
        "ListOnEOS": False,
        "AnalyticsEnabled": False,
        "AutoSaveCount": max(2, stop_after_saves),
        "AutoSaveInterval": save_interval,
        "AutoSaveIntervalVariance": 0,
        "DumpPersistenceSummaryOnSave": True,
        "StorePersistenceDebugData": True,
        "ServerFps": 30,
        "LowerFPSWhenEmpty": False,
        "Rcon": {"Enabled": False, "BindAddress": "127.0.0.1"},
        "API": {"Enabled": False, "BindAddress": "127.0.0.1"},
    }
    (profile / "Settings/ServerHostSettings.json").write_text(
        json.dumps(settings, indent=2) + "\n", encoding="utf-8"
    )

    log_path = work_dir / "server-unity.log"
    cmd = [
        str(server_dir / "VRisingServer.exe"),
        "-batchmode",
        "-nographics",
        "-persistentDataPath",
        str(profile),
        "-logFile",
        str(log_path),
        "-bindAddress",
        "127.0.0.1",
        "-lanMode",
        "true",
        "-listOnSteam",
        "false",
        "-listOnEOS",
        "false",
        "-saveName",
        "vrising-rs-oracle",
        "-saveInterval",
        str(save_interval),
        "-saveVariance",
        "0",
        "-dumpPersistenceSummaryOnSave",
        "true",
        "-storePersistenceDebugData",
        "true",
    ]
    env = os.environ.copy()
    env["SteamAppId"] = "1604030"

    started = time.monotonic()
    startup_s = None
    reason = "exited"
    with (work_dir / "server-stdout.log").open("w", encoding="utf-8", errors="replace") as out:
        proc = subprocess.Popen(
            cmd, cwd=server_dir, env=env, stdout=out, stderr=subprocess.STDOUT
        )
        try:
            while proc.poll() is None:
                elapsed = time.monotonic() - started
                text = log_path.read_text(errors="replace") if log_path.exists() else ""
                if startup_s is None and STARTUP_MARKER in text:
                    startup_s = round(elapsed, 3)
                    print(f"[oracle] Startup completed at {startup_s}s", flush=True)
                saves = parse_persistence_events(text)
                if stop_after_saves and len(saves) >= stop_after_saves:
                    reason = "target_saves_reached"
                    break
                if elapsed >= duration:
                    reason = "duration_reached"
                    break
                time.sleep(min(1.0, max(0.1, duration - elapsed)))
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=5)

    text = log_path.read_text(errors="replace") if log_path.exists() else ""
    saves_dir = profile / "Saves/v4/vrising-rs-oracle"
    save_files = sorted(
        str(p) for p in saves_dir.glob("AutoSave_*.save.gz")
    ) if saves_dir.is_dir() else []

    report = {
        "observed_at_utc": datetime.now(timezone.utc).isoformat(),
        "pinned_build": PINNED_BUILD,
        "startup_completed": STARTUP_MARKER in text,
        "startup_seconds": startup_s,
        "elapsed_seconds": round(time.monotonic() - started, 3),
        "reason": reason,
        "exit_code": proc.returncode,
        "persistence_events": parse_persistence_events(text),
        "save_files": save_files,
        "work_dir": str(work_dir),
    }
    (work_dir / "oracle_report.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    return report


def main() -> None:
    if sys.platform != "win32":
        raise SystemExit("server_oracle.py requires Windows")
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--server",
        type=Path,
        default=Path(r"e:\Games\steamapps\common\VRising\VRising_Server"),
    )
    ap.add_argument("--work-dir", type=Path, required=True)
    ap.add_argument("--stop-after-saves", type=int, default=2)
    ap.add_argument("--duration", type=int, default=120)
    ap.add_argument("--save-interval", type=int, default=10)
    ap.add_argument("--port", type=int, default=19886)
    args = ap.parse_args()
    report = run_oracle(
        args.server,
        args.work_dir,
        args.stop_after_saves,
        args.duration,
        args.save_interval,
        args.port,
    )
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()

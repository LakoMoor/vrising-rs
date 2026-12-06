#!/usr/bin/env python3
"""Assemble PNG frame sequences from vrising-client into crisp animated GIFs."""
from __future__ import annotations

import argparse
from pathlib import Path
from PIL import Image


def build_gif(frames_dir: Path, out_path: Path, fps: float, max_width: int) -> None:
    paths = sorted(frames_dir.glob("frame_*.png"))
    if not paths:
        raise SystemExit(f"No frame_*.png found in {frames_dir}")
    duration_ms = max(20, int(round(1000.0 / fps)))
    imgs = []
    for p in paths:
        im = Image.open(p).convert("RGB")
        if max_width and im.width > max_width:
            h = int(round(im.height * (max_width / im.width)))
            im = im.resize((max_width, h), Image.Resampling.LANCZOS)
        imgs.append(im.quantize(colors=256, method=Image.Quantize.MEDIANCUT))
    out_path.parent.mkdir(parents=True, exist_ok=True)
    imgs[0].save(
        out_path,
        save_all=True,
        append_images=imgs[1:],
        duration=duration_ms,
        loop=0,
        optimize=True,
    )
    print(f"Wrote {out_path} ({len(imgs)} frames @ {fps}fps, {out_path.stat().st_size} bytes)")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("frames_dir", type=Path)
    ap.add_argument("out_gif", type=Path)
    ap.add_argument("--fps", type=float, default=15.0)
    ap.add_argument("--max-width", type=int, default=800)
    args = ap.parse_args()
    build_gif(args.frames_dir, args.out_gif, args.fps, args.max_width)


if __name__ == "__main__":
    main()

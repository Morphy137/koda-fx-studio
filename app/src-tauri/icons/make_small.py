"""Simplifies the icon renders of 32 px and below, where the background track and the small
waveform of `source.svg` blur into noise.

Usage (from the repo root), after `npx tauri icon src-tauri/icons/source.svg` in app/:
python app/src-tauri/icons/make_small.py
Requires Node (the Tauri CLI from app/node_modules). Rewrites 32x32.png, Square30x30Logo.png and
the 16, 24 and 32 px frames of icon.ico, keeping the order of the frames.
"""

import re
import shutil
import struct
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
APP = HERE.parents[1]
SMALL_SIZES = (16, 24, 30, 32)


def small_source() -> str:
    svg = (HERE / "source.svg").read_text(encoding="utf-8")
    # The track is the only #e6d5b3 path; the waveform is the only 3 px stroke.
    svg, track = re.subn(r'<path [^>]*stroke="#e6d5b3"[^>]*/>', "", svg)
    svg, wave = re.subn(r'<path [^>]*stroke-width="3"[^>]*/>', "", svg)
    if (track, wave) != (1, 1):
        raise SystemExit("source.svg changed: update the patterns in make_small.py")
    return svg


def render(folder: Path) -> dict[int, bytes]:
    source = folder / "small.svg"
    source.write_text(small_source(), encoding="utf-8")
    npx = shutil.which("npx") or "npx"
    sizes = ",".join(str(size) for size in SMALL_SIZES)
    subprocess.run(
        [npx, "tauri", "icon", str(source), "--output", str(folder / "out"), "--png", sizes],
        cwd=APP,
        check=True,
    )
    return {size: (folder / "out" / f"{size}x{size}.png").read_bytes() for size in SMALL_SIZES}


def patch_ico(path: Path, frames: dict[int, bytes]) -> None:
    data = path.read_bytes()
    count = struct.unpack_from("<H", data, 4)[0]
    entries = []
    for index in range(count):
        entry = struct.unpack_from("<BBBBHHII", data, 6 + 16 * index)
        width, length, offset = entry[0] or 256, entry[6], entry[7]
        entries.append((entry, frames.get(width, data[offset : offset + length])))
    header = bytearray(data[:6])
    offset = 6 + 16 * count
    for entry, image in entries:
        header += struct.pack("<BBBBHHII", *entry[:6], len(image), offset)
        offset += len(image)
    path.write_bytes(bytes(header) + b"".join(image for _, image in entries))


def main() -> None:
    with tempfile.TemporaryDirectory() as temp:
        frames = render(Path(temp))
    (HERE / "32x32.png").write_bytes(frames[32])
    (HERE / "Square30x30Logo.png").write_bytes(frames[30])
    patch_ico(HERE / "icon.ico", {size: frames[size] for size in (16, 24, 32)})


if __name__ == "__main__":
    main()

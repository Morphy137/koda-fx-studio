"""Regenerates the NSIS installer bitmaps from the app icon.

Usage (from the repo root): python app/src-tauri/installer/make_images.py
Requires Pillow. NSIS needs 24-bit BMPs: 164x314 (sidebar) and 150x57 (header).
"""

from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ICON = HERE.parent / "icons" / "icon.png"
TOP = (247, 235, 211)  # #f7ebd3, icon face
BOTTOM = (217, 196, 156)  # #d9c49c, icon shadow


def vertical_gradient(size: tuple[int, int]) -> Image.Image:
    width, height = size
    image = Image.new("RGB", size)
    for y in range(height):
        t = y / (height - 1)
        row = tuple(round(a + (b - a) * t) for a, b in zip(TOP, BOTTOM))
        image.paste(row, (0, y, width, y + 1))
    return image


def icon(size: int) -> Image.Image:
    return Image.open(ICON).convert("RGBA").resize((size, size), Image.LANCZOS)


def sidebar() -> None:
    image = vertical_gradient((164, 314))
    mark = icon(92)
    image.paste(mark, (36, 74), mark)
    image.save(HERE / "sidebar.bmp")


def header() -> None:
    image = Image.new("RGB", (150, 57), (255, 255, 255))
    mark = icon(45)
    image.paste(mark, (150 - 45 - 6, 6), mark)
    image.save(HERE / "header.bmp")


if __name__ == "__main__":
    sidebar()
    header()

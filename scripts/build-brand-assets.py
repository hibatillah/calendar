# /// script
# requires-python = ">=3.11"
# dependencies = ["resvg-py", "pillow"]
# ///
"""Rasterise the master SVGs in assets/brand/ into the Windows icons and installer images.

Usage: uv run scripts/build-brand-assets.py

Writes assets/brand/brief.ico (app icon), tray-light-taskbar.ico, tray-dark-taskbar.ico and
installer/windows/banner.bmp, dialog.bmp. Sizes 24 px and below use the small cut from the icon
sheet (wider gap between tile and sun).
"""
import io
import struct
from pathlib import Path

import resvg_py
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "assets" / "brand"
INSTALLER = ROOT / "installer" / "windows"

PAPER = "#FAFAF7"
INK = "#171717"
APP_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)
TRAY_SIZES = (16, 20, 24, 32, 40, 48)
SMALL_CUT_LIMIT = 24


def render(svg_text: str, width: int, height: int | None = None) -> bytes:
    return bytes(resvg_py.svg_to_bytes(svg_string=svg_text, width=width, height=height or width))


def write_ico(path: Path, frames: list[tuple[int, bytes]]) -> None:
    """Writes PNG-compressed frames as one .ico (Windows Vista and later)."""
    header = struct.pack("<HHH", 0, 1, len(frames))
    offset = 6 + 16 * len(frames)
    entries = b""
    payload = b""
    for size, png in frames:
        dimension = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dimension, dimension, 0, 0, 1, 32, len(png), offset)
        payload += png
        offset += len(png)
    path.write_bytes(header + entries + payload)
    print("wrote", path.relative_to(ROOT), [size for size, _ in frames])


def write_bmp(path: Path, png: bytes) -> None:
    Image.open(io.BytesIO(png)).convert("RGB").save(path, format="BMP")
    print("wrote", path.relative_to(ROOT))


def mark_group(path: Path) -> str:
    """The inner shapes of a mark SVG, to place inside a larger canvas."""
    text = path.read_text(encoding="utf-8")
    return text[text.index(">") + 1 : text.rindex("</svg>")]


def installer_images() -> None:
    mark = mark_group(BRAND / "mark-on-dark.svg")
    banner = (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 493 58" width="493" height="58">'
        f'<rect width="493" height="58" fill="{PAPER}"/>'
        f'<rect y="57" width="493" height="1" fill="#E7E5DE"/>'
        f'<rect x="433" y="9" width="40" height="40" rx="10" fill="{INK}"/>'
        f'<g transform="translate(439 15) scale(0.109)">{mark}</g></svg>'
    )
    dialog = (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 493 312" width="493" height="312">'
        f'<rect width="493" height="312" fill="{PAPER}"/>'
        f'<rect width="164" height="312" fill="{INK}"/>'
        f'<g transform="translate(34 40) scale(0.375)">{mark}</g></svg>'
    )
    write_bmp(INSTALLER / "banner.bmp", render(banner, 493, 58))
    write_bmp(INSTALLER / "dialog.bmp", render(dialog, 493, 312))


def main() -> None:
    app_large = (BRAND / "app-icon.svg").read_text(encoding="utf-8")
    app_small = (BRAND / "app-icon-small.svg").read_text(encoding="utf-8")
    write_ico(
        BRAND / "brief.ico",
        [(size, render(app_small if size <= SMALL_CUT_LIMIT else app_large, size)) for size in APP_SIZES],
    )
    for name in ("tray-light-taskbar", "tray-dark-taskbar"):
        svg = (BRAND / f"{name}.svg").read_text(encoding="utf-8")
        write_ico(BRAND / f"{name}.ico", [(size, render(svg, size)) for size in TRAY_SIZES])
    installer_images()


if __name__ == "__main__":
    main()

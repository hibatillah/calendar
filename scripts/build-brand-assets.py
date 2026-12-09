# /// script
# requires-python = ">=3.11"
# dependencies = ["resvg-py", "pillow"]
# ///
"""Rasterise the master SVGs in assets/brand/ into the Windows icons and installer images.

Usage: uv run scripts/build-brand-assets.py

Writes assets/brand/brief.ico (the full-bleed mark at every size; frames up to 48 px are rendered from an
optically tuned copy of mark.svg so "Tue" and the "6" stay readable) and installer/windows/banner.bmp,
dialog.bmp. The tray uses the same icon, so there are no separate tray icons.
"""
import io
import re
import struct
from pathlib import Path

import resvg_py
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "assets" / "brand"
INSTALLER = ROOT / "installer" / "windows"

PAPER = "#FAFAF7"
INK = "#171717"
SMALL_APP_SIZES = (16, 20, 24, 32, 40, 48)
FULL_APP_SIZES = (64, 128, 256)
TUE_SCALE, SIX_SCALE = 1.5, 1.1
# (Tue, 6) stroke widths in 256-unit space per small frame size.
SMALL_STROKES = {16: (3.5, 3), 20: (3, 2.5), 24: (2.5, 2.5), 32: (2, 2), 40: (2, 2), 48: (1.5, 1.5)}
LARGE_MARGIN = 2  # transparent units around the tile in the 64 px and larger frames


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


def full_bleed(full_svg: str, margin: float) -> str:
    """mark.svg with its viewBox cropped to the tile (x/y 16..240) plus `margin` units on each side."""
    inset = 16 - margin
    return full_svg.replace('viewBox="0 0 256 256"', f'viewBox="{inset} {inset} {224 + 2 * margin} {224 + 2 * margin}"')


def small_variant(full_svg: str, tue_stroke: float, six_stroke: float) -> str:
    """The full-bleed mark with a larger, heavier "Tue" and "6" so they stay readable at 16-48 px."""
    shapes = re.findall(r'<path fill="(#[0-9A-Fa-f]+)" fill-rule="evenodd" d="([^"]+)"/>', full_svg)
    (tue_fill, tue_path), (six_fill, six_path) = shapes
    # Scales are applied about the centre of each glyph (Tue at 128.5 64.5, the 6 at 128 159).
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="16 16 224 224">'
        '<rect x="16" y="16" width="224" height="224" rx="52.5" fill="#333"/>'
        '<rect x="19" y="19" width="218" height="218" rx="49.5" fill="#202020"/>'
        f'<path transform="translate(128.5 74) scale({TUE_SCALE}) translate(-128.5 -64.5)" fill="{tue_fill}" '
        f'stroke="{tue_fill}" stroke-width="{tue_stroke}" stroke-linejoin="round" fill-rule="evenodd" d="{tue_path}"/>'
        f'<path transform="translate(128 164) scale({SIX_SCALE}) translate(-128 -159)" fill="{six_fill}" '
        f'stroke="{six_fill}" stroke-width="{six_stroke}" stroke-linejoin="round" fill-rule="evenodd" d="{six_path}"/>'
        "</svg>"
    )


def render_smooth(svg_text: str, size: int) -> bytes:
    """Renders at 4x and box-filters down (no ringing around the glyphs)."""
    big = Image.open(io.BytesIO(render(svg_text, size * 4))).convert("RGBA")
    out = io.BytesIO()
    big.resize((size, size), Image.BOX).save(out, format="PNG")
    return out.getvalue()


def installer_images() -> None:
    mark = mark_group(BRAND / "mark.svg")
    banner = (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 493 58" width="493" height="58">'
        f'<rect width="493" height="58" fill="{PAPER}"/>'
        f'<rect y="57" width="493" height="1" fill="#E7E5DE"/>'
        f'<g transform="translate(433 9) scale(0.15625)">{mark}</g></svg>'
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
    full = (BRAND / "mark.svg").read_text(encoding="utf-8")
    frames = []
    for size in SMALL_APP_SIZES:
        tue_stroke, six_stroke = SMALL_STROKES[size]
        frames.append((size, render_smooth(small_variant(full, tue_stroke, six_stroke), size)))
    large = full_bleed(full, LARGE_MARGIN)
    frames += [(size, render_smooth(large, size)) for size in FULL_APP_SIZES]
    write_ico(BRAND / "brief.ico", frames)
    installer_images()


if __name__ == "__main__":
    main()

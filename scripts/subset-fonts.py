# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools", "brotli"]
# ///
"""Subset the Geist fonts to Latin into assets/fonts/. Usage: uv run scripts/subset-fonts.py <geist npm package dir>

Get the package with `bun add geist` in a scratch directory outside the repository (OFL 1.1).
"""
import sys
from pathlib import Path

from fontTools import subset

LATIN_RANGES = (
    "U+0020-007E,U+00A0-017F,U+0218-021B,U+02C6,U+02DA,U+02DC,U+2010-2015,U+2018-201E,"
    "U+2020-2022,U+2026,U+2030,U+2032,U+2033,U+2039,U+203A,U+20AC,U+2122,U+2190-2193,"
    "U+2212,U+2318,U+2325,U+21E7,U+21B5"
)
FEATURES = ["kern", "liga", "calt", "ccmp", "locl", "mark", "mkmk", "tnum", "case", "ss01"]
FILES = {
    "geist-sans/Geist-Regular.ttf": "Geist-Regular.ttf",
    "geist-sans/Geist-Medium.ttf": "Geist-Medium.ttf",
    "geist-sans/Geist-SemiBold.ttf": "Geist-SemiBold.ttf",
    "geist-sans/Geist-Italic.ttf": "Geist-Italic.ttf",
    "geist-mono/GeistMono-Regular.ttf": "GeistMono-Regular.ttf",
    "geist-mono/GeistMono-Medium.ttf": "GeistMono-Medium.ttf",
}


def main() -> None:
    package_directory = Path(sys.argv[1]) / "dist" / "fonts"
    output_directory = Path(__file__).resolve().parent.parent / "assets" / "fonts"
    options = subset.Options()
    options.layout_features = FEATURES
    options.hinting = False
    options.desubroutinize = True
    options.notdef_outline = True
    for source_name, output_name in FILES.items():
        font = subset.load_font(str(package_directory / source_name), options)
        subsetter = subset.Subsetter(options)
        subsetter.populate(unicodes=subset.parse_unicodes(LATIN_RANGES))
        subsetter.subset(font)
        subset.save_font(font, str(output_directory / output_name), options)
        print("wrote", output_name)


if __name__ == "__main__":
    main()

"""Renders the drawings in packaging/icon to the image files the Windows build uses.

Needs `rsvg-convert` from librsvg. Run it after changing a drawing, and commit the images.
"""
from pathlib import Path
import struct
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
DRAWINGS = ROOT / "packaging" / "icon"
WINDOWS = ROOT / "packaging" / "windows"
# The largest size the small drawing is meant for.
SMALL = 40
EXECUTABLE_SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
# The sizes Windows asks of every packaged app.
PACKAGE_SIZES = [16, 24, 32, 48, 256]
SCALES = [100, 200, 400]


def render(size, canvas=None):
    """Returns a PNG of the icon `size` pixels wide, centred on a transparent canvas."""
    canvas = canvas or size
    name = "bluebabel-small.svg" if size <= SMALL else "bluebabel.svg"
    margin = (canvas - size) // 2
    return subprocess.check_output([
        "rsvg-convert", f"--width={size}", f"--height={size}",
        f"--page-width={canvas}", f"--page-height={canvas}", f"--left={margin}", f"--top={margin}",
        DRAWINGS / name,
    ])


def ico(sizes):
    """Returns an ICO file, which is a directory of images followed by the images."""
    images = [render(size) for size in sizes]
    offset = 6 + 16 * len(images)
    directory = struct.pack("<HHH", 0, 1, len(images))
    for size, image in zip(sizes, images):
        # One byte holds a width or a height, and zero stands for 256.
        side = size % 256
        directory += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(image), offset)
        offset += len(image)
    return directory + b"".join(images)


def main():
    (WINDOWS / "bluebabel.ico").write_bytes(ico(EXECUTABLE_SIZES))
    assets = WINDOWS / "Assets"
    for size in PACKAGE_SIZES:
        (assets / f"Square44x44Logo.targetsize-{size}.png").write_bytes(render(size))
    for scale in SCALES:
        for name, size, canvas in [
            ("Square44x44Logo", 44, 44),
            ("Square150x150Logo", 96, 150),
            ("StoreLogo", 50, 50),
        ]:
            image = render(size * scale // 100, canvas * scale // 100)
            (assets / f"{name}.scale-{scale}.png").write_bytes(image)


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))

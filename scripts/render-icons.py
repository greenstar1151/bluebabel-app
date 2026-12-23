"""Renders the drawings in packaging/icon to the images each platform's app uses.

Needs `rsvg-convert` from librsvg, and macOS for `iconutil`. Run it after changing a
drawing, and commit the images.
"""
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
DRAWINGS = ROOT / "packaging" / "icon"
WINDOWS = ROOT / "packaging" / "windows"
MACOS = ROOT / "packaging" / "macos"
LINUX = ROOT / "packaging" / "linux" / "share" / "icons" / "hicolor"
# The app ID, by which a Linux desktop finds the icon.
APP_ID = "dev.bluebabel.app"
EXECUTABLE_SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
# The sizes Windows asks of every packaged app.
PACKAGE_SIZES = [16, 24, 32, 48, 256]
SCALES = [100, 200, 400]
# The widths in points and the scales of the images in the macOS icon. macOS 27 draws images
# of 16 and 32 points at scale 1 on a grey plate, whatever their outline. Without them it
# scales a larger image down.
BUNDLE_IMAGES = [(32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)]
THEME_SIZES = [16, 24, 32, 48, 128, 256]


def render(size, canvas=None):
    """Returns a PNG of the icon `size` pixels wide, centred on a transparent canvas."""
    canvas = canvas or size
    drawing = DRAWINGS / f"bluebabel-{size}.svg"
    if not drawing.exists():
        drawing = DRAWINGS / "bluebabel.svg"
    margin = (canvas - size) // 2
    return subprocess.check_output([
        "rsvg-convert", f"--width={size}", f"--height={size}",
        f"--page-width={canvas}", f"--page-height={canvas}", f"--left={margin}", f"--top={margin}",
        drawing,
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


def render_windows():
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


def render_macos():
    with tempfile.TemporaryDirectory(suffix=".iconset") as images:
        for points, scale in BUNDLE_IMAGES:
            canvas = points * scale
            # The tile of a macOS icon is 824 units wide on a canvas of 1024. The tile in the
            # drawing reaches that width when the drawing is 942 units wide.
            margin = round(canvas * 41 / 1024)
            suffix = "" if scale == 1 else f"@{scale}x"
            image = render(canvas - 2 * margin, canvas)
            (Path(images) / f"icon_{points}x{points}{suffix}.png").write_bytes(image)
        subprocess.run(
            ["iconutil", "--convert", "icns", "--output", MACOS / "BlueBabel.icns", images],
            check=True,
        )


def render_linux():
    for size in THEME_SIZES:
        image = LINUX / f"{size}x{size}" / "apps" / f"{APP_ID}.png"
        image.parent.mkdir(parents=True, exist_ok=True)
        image.write_bytes(render(size))
    scalable = LINUX / "scalable" / "apps" / f"{APP_ID}.svg"
    scalable.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(DRAWINGS / "bluebabel.svg", scalable)


if __name__ == "__main__":
    try:
        render_windows()
        render_macos()
        render_linux()
    except (OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))

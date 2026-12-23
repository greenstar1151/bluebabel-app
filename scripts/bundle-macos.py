from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile

from release_build import EXECUTABLE, ROOT, TARGET, build_executable
from third_party import write_notices


PACKAGING = ROOT / "packaging" / "macos"
BUNDLE_ID = "dev.bluebabel.app"


def bundle_identifier(bundle):
    try:
        with (bundle / "Contents" / "Info.plist").open("rb") as info:
            metadata = plistlib.load(info)
    except (FileNotFoundError, NotADirectoryError, plistlib.InvalidFileException):
        return None
    return metadata.get("CFBundleIdentifier") if isinstance(metadata, dict) else None


def install_bundle(staged, bundle, previous):
    if bundle.is_symlink() or (bundle.exists() and bundle_identifier(bundle) != BUNDLE_ID):
        raise ValueError(f"A different file already exists at {bundle}")
    if bundle.exists():
        bundle.rename(previous)
    try:
        staged.rename(bundle)
    except OSError:
        if previous.exists() and not bundle.exists():
            previous.rename(bundle)
        raise
    if previous.exists():
        shutil.rmtree(previous)


def build_bundle():
    if sys.platform != "darwin":
        raise ValueError("The macOS app bundle must be built on macOS")

    executable = build_executable()
    description = subprocess.check_output(["file", "-b", executable], text=True)
    if "Mach-O" not in description:
        raise ValueError(f"Cargo built a non-macOS executable at {executable}")
    bundle = TARGET / "BlueBabel.app"
    TARGET.mkdir(exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=".bluebabel-bundle-", dir=TARGET))
    staged = staging / bundle.name
    previous = staging / "previous.app"
    try:
        contents = staged / "Contents"
        binaries = contents / "MacOS"
        resources = contents / "Resources"
        binaries.mkdir(parents=True)
        resources.mkdir()
        shutil.copyfile(PACKAGING / "Info.plist", contents / "Info.plist")
        shutil.copyfile(PACKAGING / "BlueBabel.icns", resources / "BlueBabel.icns")
        write_notices(resources, "macos")
        shutil.copy2(executable, binaries / EXECUTABLE)
        subprocess.run(["codesign", "--force", "--sign", "-", staged], check=True)
        subprocess.run(["codesign", "--verify", "--strict", staged], check=True)
        install_bundle(staged, bundle, previous)
    finally:
        if previous.exists():
            print(f"The previous bundle is available at {previous}", file=sys.stderr)
        else:
            shutil.rmtree(staging)
    print(bundle)


if __name__ == "__main__":
    try:
        build_bundle()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))

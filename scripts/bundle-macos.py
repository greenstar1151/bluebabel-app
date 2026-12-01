from pathlib import Path
import json
import plistlib
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
EXECUTABLE = "bluebabel-app"
BUNDLE_ID = "dev.bluebabel.app"


def build_executable():
    command = [
        "cargo", "build", "--locked", "--release", "--bin", EXECUTABLE,
        "--message-format=json-render-diagnostics",
    ]
    executable = None
    with subprocess.Popen(command, cwd=ROOT, text=True, stdout=subprocess.PIPE) as cargo:
        for line in cargo.stdout:
            try:
                message = json.loads(line)
            except json.JSONDecodeError:
                sys.stderr.write(line)
                continue
            if message["reason"] == "compiler-message":
                sys.stderr.write(message["message"].get("rendered") or "")
            if (
                message["reason"] == "compiler-artifact"
                and message["target"]["name"] == EXECUTABLE
                and "bin" in message["target"]["kind"]
                and message["executable"]
            ):
                executable = ROOT / message["executable"]
        if cargo.wait():
            raise subprocess.CalledProcessError(cargo.returncode, command)

    if executable is None:
        raise ValueError(f"Cargo did not report the {EXECUTABLE} executable")
    description = subprocess.check_output(["file", "-b", executable], text=True)
    if "Mach-O" not in description:
        raise ValueError(f"Cargo built a non-macOS executable at {executable}")
    return executable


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
    bundle = TARGET / "BlueBabel.app"
    TARGET.mkdir(exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=".bluebabel-bundle-", dir=TARGET))
    staged = staging / bundle.name
    previous = staging / "previous.app"
    try:
        binaries = staged / "Contents" / "MacOS"
        binaries.mkdir(parents=True)
        shutil.copyfile(ROOT / "packaging" / "macos" / "Info.plist", binaries.parent / "Info.plist")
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

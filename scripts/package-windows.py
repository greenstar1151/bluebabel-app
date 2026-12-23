"""Builds the MSIX package of the Windows app.

Windows installs a package only when it is signed with a certificate the computer trusts.
"""
from pathlib import Path
from string import Template
from xml.sax.saxutils import escape
import argparse
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

from release_build import EXECUTABLE, ROOT, TARGET, build_executable
from third_party import write_notices


PACKAGING = ROOT / "packaging" / "windows"
NAME = "dev.bluebabel.app"
# The publisher of an unsigned package.
PUBLISHER = "CN=BlueBabel"
# Without a `packaging` element, the index keeps the images for every scale in one file.
RESOURCE_INDEX = """<?xml version="1.0" encoding="utf-8"?>
<resources targetOsVersion="10.0.0" majorVersion="1">
  <index root="\\" startIndexAt="\\">
    <default>
      <qualifier name="Language" value="en-US" />
      <qualifier name="Contrast" value="standard" />
      <qualifier name="Scale" value="100" />
      <qualifier name="TargetSize" value="256" />
      <qualifier name="Theme" value="dark" />
      <qualifier name="AlternateForm" value="" />
    </default>
    <indexer-config
        type="folder"
        foldernameAsQualifier="true"
        filenameAsQualifier="true"
        qualifierDelimiter="." />
  </index>
</resources>
"""


def run(tool, *arguments):
    # What the tools report goes to standard error, like Cargo's output.
    subprocess.run([tool, *arguments], check=True, stdout=sys.stderr)


def sdk_tools():
    """Returns the directory of the newest Windows SDK's packaging tools."""
    import winreg

    try:
        with winreg.OpenKey(
            winreg.HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows Kits\Installed Roots",
            access=winreg.KEY_READ | winreg.KEY_WOW64_32KEY,
        ) as key:
            kits = Path(winreg.QueryValueEx(key, "KitsRoot10")[0])
    except FileNotFoundError:
        raise ValueError("The Windows SDK is not installed") from None
    host = "arm64" if platform.machine() == "ARM64" else "x64"
    directories = [
        tools
        for tools in (kits / "bin").glob(f"10.*/{host}")
        if (tools / "makeappx.exe").is_file()
    ]
    if not directories:
        raise ValueError(f"The Windows SDK in {kits} has no packaging tools")
    return max(directories, key=lambda tools: [int(part) for part in tools.parent.name.split(".")])


def package_version():
    """Returns the app's version as the four numbers a package has."""
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError(f"A package version holds only numbers, and the app's is {version}")
    return f"{version}.0"


def inspect_executable(executable):
    """Returns the architecture the executable was built for, as a package names it."""
    contents = executable.read_bytes()
    # `RUSTFLAGS` in the environment replaces the flags in `.cargo/config.toml`.
    if b"vcruntime" in contents.lower():
        raise ValueError(f"{executable} needs the Visual C++ runtime. Build without RUSTFLAGS set.")
    header = int.from_bytes(contents[0x3C:0x40], "little")
    machine = int.from_bytes(contents[header + 4:header + 6], "little")
    architectures = {0x8664: "x64", 0xAA64: "arm64"}
    if contents[header:header + 4] != b"PE\0\0" or machine not in architectures:
        raise ValueError(f"{executable} is not a 64-bit Windows executable")
    return architectures[machine]


def certificate_subject(thumbprint):
    """Returns the subject of a certificate in the user's store."""
    if not re.fullmatch(r"[0-9A-Fa-f]{40}", thumbprint):
        raise ValueError("A certificate's thumbprint has 40 hexadecimal digits")
    # Windows PowerShell cannot load the modules of PowerShell 7, whose paths it inherits
    # when this script was started from there.
    environment = {
        name: value for name, value in os.environ.items() if name.upper() != "PSMODULEPATH"
    }
    return subprocess.check_output([
        "powershell", "-NoProfile", "-Command",
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8; "
        f"(Get-Item -ErrorAction Stop Cert:\\CurrentUser\\My\\{thumbprint}).Subject",
    ], env=environment, text=True, encoding="utf-8").strip()


def copy_assets(assets):
    shutil.copytree(PACKAGING / "Assets", assets)
    # Windows sets an icon on a plate of its own unless it finds the icon again under the
    # names for a dark and a light theme.
    for icon in list(assets.glob("*.targetsize-*.png")):
        for theme in ["unplated", "lightunplated"]:
            shutil.copyfile(icon, icon.with_name(f"{icon.stem}_altform-{theme}.png"))


def build_package(certificate):
    if sys.platform != "win32":
        raise ValueError("The Windows package must be built on Windows")

    tools = sdk_tools()
    version = package_version()
    publisher = certificate_subject(certificate) if certificate else PUBLISHER
    executable = build_executable()
    architecture = inspect_executable(executable)
    package = TARGET / "BlueBabel.msix"
    TARGET.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".bluebabel-package-", dir=TARGET) as staging:
        contents = Path(staging) / "contents"
        copy_assets(contents / "Assets")
        index = Path(staging) / "priconfig.xml"
        index.write_text(RESOURCE_INDEX, encoding="utf-8")
        resources = Path(staging) / "resources.pri"
        run(
            tools / "makepri.exe", "new", "/pr", contents, "/cf", index, "/in", NAME,
            "/of", resources,
        )
        resources.replace(contents / resources.name)
        manifest = Template((PACKAGING / "AppxManifest.xml").read_text(encoding="utf-8"))
        (contents / "AppxManifest.xml").write_text(
            manifest.substitute(
                name=NAME,
                publisher=escape(publisher, {'"': "&quot;"}),
                version=version,
                architecture=architecture,
            ),
            encoding="utf-8",
        )
        shutil.copyfile(executable, contents / f"{EXECUTABLE}.exe")
        write_notices(contents, "windows")
        staged = Path(staging) / package.name
        run(tools / "makeappx.exe", "pack", "/d", contents, "/p", staged)
        if certificate:
            run(tools / "signtool.exe", "sign", "/fd", "SHA256", "/sha1", certificate, staged)
        staged.replace(package)
    print(package)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--certificate",
        metavar="THUMBPRINT",
        help="sign the package with this code signing certificate from your personal store",
    )
    try:
        build_package(parser.parse_args().certificate)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))

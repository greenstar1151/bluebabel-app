"""Collects the licenses of the software the app contains into packaging/licenses.

The app shows the result, and the scripts that package the app write it to a text file.
Run this after changing a dependency or the Rust toolchain, and commit the result.
With --check, it only checks whether the committed file is up to date.
"""
from pathlib import Path
import argparse
import html
import json
import re
import subprocess
import sys
import textwrap
import tomllib

from third_party import COLLECTION, LICENSES, ROOT


TARGETS = {
    "linux": ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"],
    "macos": ["aarch64-apple-darwin", "x86_64-apple-darwin"],
    "windows": ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"],
}
# The files of a package that hold its license or a notice the license asks to pass on.
NOTICE = re.compile(r"licen[sc]e|copying|copyright|notice|authors", re.IGNORECASE)
NOT_NOTICES = {".c", ".h", ".html", ".json", ".py", ".rs", ".sh", ".toml"}
# A package can also hold code from elsewhere whose license is only in a comment beside it.
SOURCES = {".c", ".cc", ".cpp", ".h", ".hlsl", ".m", ".metal", ".rs", ".wgsl", ".xml"}
PERMISSION = re.compile(
    r"redistribution and use in source|permission is hereby granted|permission to use, copy"
    r"|software is provided .as.is",
    re.IGNORECASE,
)
# The XML files of Wayland protocols, which become code, have an element for the notice.
PROTOCOL = re.compile(r"<copyright>(.+?)</copyright>", re.DOTALL)
# Finds a copyright holder, even when named on the line after the years.
HOLDER = re.compile(r"(?:copyright|\(c\)|©)(?:[\W\d]|\(c\)|\bby\b)*(.+)", re.IGNORECASE)
# Directories whose contents do not become part of the app.
NOT_BUILT = re.compile(
    r"\b(tests?|testing|examples?|bench(es|marks?)?|tools|fonts)\b", re.IGNORECASE
)


def cargo(*arguments):
    return subprocess.check_output(["cargo", *arguments], cwd=ROOT, text=True, encoding="utf-8")


def packages():
    """Returns the packages the app is built from, each with the platforms that use it."""
    found = {}
    for platform, target in (
        (platform, target) for platform, targets in TARGETS.items() for target in targets
    ):
        metadata = json.loads(
            cargo("metadata", "--locked", "--format-version=1", f"--filter-platform={target}")
        )
        by_name = {
            (package["name"], package["version"]): package for package in metadata["packages"]
        }
        tree = cargo(
            "tree", "--locked", "--edges=normal", f"--target={target}", "--prefix=none",
            "--no-dedupe", "--format={p}",
        )
        for line in set(tree.splitlines()):
            name, version = line.split()[:2]
            package = by_name[name, version.removeprefix("v")]
            # Packages without a source are the app's own.
            if package["source"]:
                found.setdefault(package["id"], (package, set()))[1].add(platform)
    return found.values()


def normalized(text):
    lines = [line.rstrip() for line in text.replace("\f", "\n").splitlines()]
    return "\n".join(lines).strip("\n") + "\n"


def read(path):
    return normalized(path.read_text(encoding="utf-8"))


def words(text):
    """Returns the lowercased words of the text, ignoring layout, punctuation, and numbers."""
    return " ".join(re.findall(r"[^\W\d_]+", text.lower()))


def comments(source):
    """Yields comment blocks from a source file without their markers."""
    lines = []
    in_block = False
    for line in source.splitlines():
        line = line.strip()
        if in_block or line.startswith(("//", "/*")):
            in_block = (in_block or line.startswith("/*")) and "*/" not in line
            lines.append(re.sub(r"^((//+!?|/\*+!?|\*+/?)\s*)+|\*+/$", "", line))
        elif lines:
            yield "\n".join(lines)
            lines = []
    if lines:
        yield "\n".join(lines)


def is_new(notice, known):
    """Returns whether a notice contains permission text with a holder or wording not in known."""
    holders = HOLDER.findall(notice)
    permissions = [part for part in re.split(r"\n\s*\n", notice) if PERMISSION.search(part)]
    return bool(permissions) and any(words(part) not in known for part in holders + permissions)


def notices(package):
    """Returns the license texts and notices a package comes with."""
    directory = Path(package["manifest_path"]).parent
    license_file = package["license_file"] and directory / package["license_file"]
    texts = []
    sources = []
    # The order must not depend on the system: Windows compares paths case-insensitively.
    for path in sorted(directory.rglob("*"), key=lambda path: path.as_posix()):
        if NOT_BUILT.search(path.parent.relative_to(directory).as_posix().replace("_", "-")):
            continue
        if path.suffix.lower() in SOURCES:
            sources.append(path)
        elif (
            path == license_file
            or NOTICE.search(path.name)
            and path.suffix.lower() not in NOT_NOTICES
        ) and path.is_file():
            texts.append(read(path))

    known = words(" ".join(texts))
    for path in sources:
        source = path.read_text(encoding="utf-8", errors="replace")
        if not PERMISSION.search(source):
            continue
        if path.suffix == ".xml":
            found = [html.unescape(notice) for notice in PROTOCOL.findall(source)]
        else:
            found = comments(source)
        for notice in found:
            if is_new(notice, known):
                texts.append(normalized(textwrap.dedent(notice)))
                known += " " + words(notice)
    return texts


def collect():
    with (LICENSES / "sources.toml").open("rb") as file:
        sources = tomllib.load(file)
    additions = {name: entry for entry in sources["packages"] for name in entry["names"]}
    components = []
    used = set()
    for package, platforms in packages():
        name = package["name"]
        addition = additions.get(name, {})
        used.add(name)
        components.append({
            "name": name,
            "version": package["version"],
            "license": addition.get("license")
            or re.sub(r"\s*/\s*", " OR ", package["license"]),
            "url": f"https://crates.io/crates/{name}/{package['version']}",
            "platforms": sorted(platforms),
            "texts": notices(package)
            + [read(LICENSES / "texts" / text) for text in addition.get("texts", [])],
        })
    with (ROOT / "rust-toolchain.toml").open("rb") as file:
        toolchain = tomllib.load(file)["toolchain"]["channel"]
    for component in sources["components"]:
        components.append({
            "name": component["name"],
            "version": toolchain if component.get("toolchain") else component.get("version"),
            "license": component["license"],
            "url": component["url"],
            "platforms": sorted(TARGETS),
            "texts": [read(LICENSES / "texts" / text) for text in component["texts"]],
        })
    components.sort(key=lambda component: (component["name"].lower(), component["version"] or ""))

    missing = [
        f"{component['name']} {component['version']} ({component['license']})"
        for component in components
        if not component["texts"]
    ]
    if missing:
        raise ValueError(
            "These packages do not include a license text. "
            "Add them to packaging/licenses/sources.toml:\n  " + "\n  ".join(missing)
        )
    if unused := additions.keys() - used:
        raise ValueError(
            "The app no longer contains these packages. "
            "Remove them from packaging/licenses/sources.toml:\n  " + "\n  ".join(sorted(unused))
        )

    # Many packages share a text, so the components refer to the texts by their position.
    # Two texts that differ only in their line breaks and indentation count as one.
    texts = {}
    for component in components:
        positions = []
        for text in component["texts"]:
            position, _ = texts.setdefault(" ".join(text.split()), (len(texts), text))
            if position not in positions:
                positions.append(position)
        component["texts"] = positions
    collection = {"components": components, "texts": [text for _, text in texts.values()]}
    return json.dumps(collection, ensure_ascii=False, indent=1) + "\n"


def main(check):
    collected = collect()
    if not check:
        COLLECTION.write_text(collected, encoding="utf-8")
    elif not COLLECTION.exists() or COLLECTION.read_text(encoding="utf-8") != collected:
        raise ValueError(
            f"{COLLECTION.relative_to(ROOT)} is out of date. Run python3 scripts/update-licenses.py."
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check", action="store_true", help="check whether the committed file is up to date"
    )
    try:
        main(parser.parse_args().check)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))

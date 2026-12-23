"""Paths and notice writer for the app's third-party licenses."""
from pathlib import Path
import json
import textwrap


ROOT = Path(__file__).resolve().parents[1]
LICENSES = ROOT / "packaging" / "licenses"
COLLECTION = LICENSES / "third-party.json"
NOTICES = "THIRD-PARTY-LICENSES.txt"


def write_notices(directory, platform):
    """Writes the third-party licenses for a platform to THIRD-PARTY-LICENSES.txt."""
    collection = json.loads(COLLECTION.read_text(encoding="utf-8"))
    components = [
        component for component in collection["components"] if platform in component["platforms"]
    ]
    titles = {}
    sections = [
        "BlueBabel contains the open-source software listed below. "
        "The license texts follow the list.\n"
    ]
    for component in components:
        title = " ".join(filter(None, [component["name"], component["version"]]))
        sections.append(f"{title}\n  License: {component['license']}\n  Source: {component['url']}\n")
        for text in component["texts"]:
            titles.setdefault(text, []).append(title)
    for text, names in titles.items():
        heading = textwrap.fill(
            ", ".join(names), 80, break_long_words=False, break_on_hyphens=False
        )
        sections.append(f"{'=' * 80}\n{heading}\n{'=' * 80}\n\n{collection['texts'][text]}")
    (directory / NOTICES).write_text("\n".join(sections), encoding="utf-8")

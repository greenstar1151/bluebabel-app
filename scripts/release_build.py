"""Builds the release executable for the scripts that package it."""
from pathlib import Path
import json
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
EXECUTABLE = "bluebabel-app"


def build_executable():
    command = [
        "cargo", "build", "--locked", "--release", "--bin", EXECUTABLE,
        "--message-format=json-render-diagnostics",
    ]
    executable = None
    with subprocess.Popen(
        command, cwd=ROOT, text=True, encoding="utf-8", stdout=subprocess.PIPE
    ) as cargo:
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
    return executable

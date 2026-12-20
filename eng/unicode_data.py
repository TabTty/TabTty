"""Shared source and output checks for the terminal's Unicode tables."""

import argparse
import hashlib
import json
from pathlib import Path


PINS = json.loads(Path(__file__).with_name("UnicodeInputs.json").read_text(encoding="utf-8"))


def read_source(directory, name):
    data = (directory / name).read_bytes()
    if hashlib.sha256(data).hexdigest() != PINS["inputs"][name]["sha256"]:
        raise ValueError(f"{name}: pinned source hash mismatch")
    return data.decode("utf-8")


def run_generator(description, name, generate):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("source", type=Path, help="Directory containing the pinned Unicode files")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = Path(__file__).resolve().parent.parent / "src/TabTty.Terminal/src" / name
    generated = generate(args.source)
    digest = hashlib.sha256(generated).hexdigest()
    if digest != PINS["outputs"][name]:
        parser.error(f"{name}: generated data differs from the pinned output hash")
    if args.check:
        if output.read_bytes() != generated:
            parser.error(f"checked-in {name} differs from the generated data")
    else:
        output.write_bytes(generated)
    print(digest)

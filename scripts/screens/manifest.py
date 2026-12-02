#!/usr/bin/env python3
"""Record and validate the actual captured screenshot sizes.

The window size a golden was captured at is part of the gate: Hyprland tiles
the window, so the bitmap size is whatever the layout gave us. `check` reads
the recorded size and treats a change as a layout change to re-capture, not
as a pixel regression.
"""

import json
import os
import struct
import sys

MANIFEST = "manifest.json"


def png_size(path):
    with open(path, "rb") as handle:
        if handle.read(8) != b"\x89PNG\r\n\x1a\n":
            return None
        header = handle.read(8)
        if header[4:8] != b"IHDR":
            return None
        return struct.unpack(">II", handle.read(8))


def load(directory):
    with open(os.path.join(directory, MANIFEST), encoding="utf-8") as handle:
        return json.load(handle)


def save(directory, data):
    with open(os.path.join(directory, MANIFEST), "w", encoding="utf-8") as handle:
        json.dump(data, handle, indent=2)
        handle.write("\n")


def check(directory, scenes):
    if not os.path.isdir(directory):
        sys.exit(f"screens: golden directory {directory} is not present; run scripts/screens.sh trampoline")
    path = os.path.join(directory, MANIFEST)
    if not os.path.isfile(path):
        sys.exit(f"screens: {path} is missing; goldens are incomplete; re-capture")
    data = load(directory)
    entries = data.get("scenes", {})
    missing = []
    for scene in scenes:
        png = os.path.join(directory, scene + ".png")
        entry = entries.get(scene)
        if not os.path.isfile(png) or not isinstance(entry, dict):
            missing.append(scene)
    if missing:
        sys.exit("screens: missing golden(s): " + ", ".join(missing) + "; re-capture")
    for scene in scenes:
        entry = entries[scene]
        size = png_size(os.path.join(directory, scene + ".png"))
        if size is None:
            sys.exit(f"screens: {scene}.png is not a readable PNG; re-capture")
        if (entry.get("width"), entry.get("height")) != size:
            sys.exit(
                f"screens: {scene}.png is {size[0]}x{size[1]} but the manifest says "
                f"{entry.get('width')}x{entry.get('height')}; re-capture"
            )
        print(f"{scene} {size[0]} {size[1]}")


def write(directory, scene, width, height):
    path = os.path.join(directory, MANIFEST)
    if os.path.isfile(path):
        data = load(directory)
    else:
        data = {"version": 1, "scenes": {}}
    data.setdefault("version", 1)
    data.setdefault("scenes", {})[scene] = {"width": width, "height": height}
    save(directory, data)


def main():
    command = sys.argv[1] if len(sys.argv) > 1 else ""
    if command == "check" and len(sys.argv) >= 4:
        check(sys.argv[2], sys.argv[3:])
    elif command == "write" and len(sys.argv) == 6:
        write(sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5]))
    elif command == "reset" and len(sys.argv) == 3:
        save(sys.argv[2], {"version": 1, "scenes": {}})
    else:
        sys.exit(
            "usage: manifest.py check <dir> <scene...> | "
            "manifest.py write <dir> <scene> <width> <height> | "
            "manifest.py reset <dir>"
        )


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Print the geometry of a Hyprland window by exact title.

Output: x y width height address. Exits 1 when no window has that title.
"""

import json
import subprocess
import sys

title = sys.argv[1] if len(sys.argv) > 1 else "Ariadne"
try:
    clients = json.loads(subprocess.check_output(["hyprctl", "clients", "-j"], text=True))
except (subprocess.CalledProcessError, json.JSONDecodeError):
    sys.exit(1)
for client in clients:
    if client.get("title") == title:
        at = client.get("at") or [0, 0]
        size = client.get("size") or [0, 0]
        print(at[0], at[1], size[0], size[1], client.get("address", ""))
        sys.exit(0)
sys.exit(1)

#!/usr/bin/env python3
"""Prepare one screenshot scene's copy of the library.

Called by screens.sh. Never touches the fixture: the caller copies the
library first and passes the copy's path.
"""

import json
import sys
import time

SCENE = sys.argv[2]
LIBRARY = sys.argv[1]

with open(LIBRARY, encoding="utf-8") as handle:
    saved = json.load(handle)

saved["grammar_enabled"] = False
saved["typewriter"] = False
saved["focus_mode"] = False
saved["zen_mode"] = False
saved["library_visible"] = True
saved["sheets_visible"] = True
saved["sidebars_visible"] = True

sheets = saved["sheets"]
groups = saved["groups"]
if not sheets:
    raise SystemExit("the fixture library has no sheets")

# Sheet 4 is the long "Write First, Present Later" demo on the fixture; it
# gives the editor and presentation scenes real prose. Fall back to the first
# sheet when the fixture changes.
primary = 4 if 4 < len(sheets) else 0


def select(kind, index, primary_sheet):
    saved["selection"] = {kind: index}
    saved["selected_sheet"] = primary_sheet
    saved["selected_sheets"] = [primary_sheet]
    if kind == "Group":
        saved["selection_id"] = groups[index]["id"]
    elif kind == "Sheet":
        saved["selection_id"] = sheets[index]["id"]
    else:
        saved["selection_id"] = None
    saved["selected_sheet_id"] = sheets[primary_sheet]["id"]
    saved["selected_sheets_ids"] = [sheets[primary_sheet]["id"]]


if SCENE == "sheets":
    # A long imported-book list. The fixture is small; sixty extra sheets in
    # their own group make the list scroll and exercise the card width, which
    # used to compound by 2 pt per card into a wide gap before the editor.
    base = sheets[primary]
    group_id = "00000000-0000-4000-8000-00000000a001"
    group_index = len(groups)
    groups.append(
        {
            "id": group_id,
            "name": "Screen chapters",
            "section": "Documents",
            "expanded": True,
            "parent": None,
            "modified": base["modified"],
        }
    )
    first = len(sheets)
    for n in range(60):
        sheet = json.loads(json.dumps(base))
        sheet["id"] = f"00000000-0000-4000-8000-{n + 1:012d}"
        sheet["group"] = group_index
        sheet["trashed"] = False
        sheet["material"] = False
        sheet["favorite"] = False
        sheet["keywords"] = []
        sheet["content"] = (
            f"# Screen chapter {n + 1}\n\n"
            "A fixed paragraph for the screenshot gate. It is long enough to "
            "wrap in the sheet card and in the editor, and it never changes "
            "between a golden capture and a check.\n"
        )
        sheets.append(sheet)
        saved["sheet_order"].append(sheet["id"])
    select("Group", group_index, first)
elif SCENE == "library":
    select("Filter", "All", primary)
else:
    select("Sheet", primary, primary)

# The app prints relative ages ("4 days ago") in the sheet list and the editor
# header. Stamp every sheet and group at prepare time so a golden captured
# today and a check run next week render the same text.
now = time.time()
seconds = int(now)
nanos = int((now - seconds) * 1_000_000_000)
stamp = {"secs_since_epoch": seconds, "nanos_since_epoch": nanos}
for sheet in sheets:
    sheet["modified"] = dict(stamp)
for group in groups:
    group["modified"] = dict(stamp)

with open(LIBRARY, "w", encoding="utf-8") as handle:
    json.dump(saved, handle, ensure_ascii=False, indent=1)
    handle.write("\n")

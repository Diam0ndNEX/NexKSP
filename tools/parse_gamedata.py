#!/usr/bin/env python3
"""Parse the stock KSP1 game data (copied from the user's install into
game-data/) into machine-readable indexes for the NexKSP 1:1 clone.

Outputs (into game-data-index/):
  parts.json    — every PART config: name, category, tech node, cost,
                  mass, modules WITH their nested blocks (atmosphereCurve,
                  propellants, ...), resources, English title.
  techtree.json — RD nodes (id, English title, cost, position) + edges
                  derived from the Parent blocks.

Usage:  py tools/parse_gamedata.py [game-data-dir]
"""
import json
import os
import re
import sys


def english(value):
    """KSP localizes via '#autoLOC_123 //#autoLOC_123 = English text'.
    Return the inline English when present, else the raw value."""
    if value is None:
        return None
    if "//" in value:
        seg = value.split("//")[-1].strip()
        if "=" in seg:
            return seg.split("=", 1)[1].strip()
    return value.strip()


def strip_comment(line):
    """Drop a trailing // comment, respecting double quotes."""
    out = []
    in_str = False
    i = 0
    while i < len(line):
        c = line[i]
        if c == '"':
            in_str = not in_str
        elif not in_str and line[i : i + 2] == "//":
            break
        out.append(c)
        i += 1
    return "".join(out)


def to_num(value):
    if value is None:
        return None
    v = strip_comment(value).strip()
    try:
        f = float(v)
        return int(f) if f.is_integer() else f
    except ValueError:
        return None


def _set(d, key, val):
    """Assign a field; repeated keys (atmosphereCurve 'key' lines) become
    a list preserving order."""
    if key in d:
        if isinstance(d[key], list):
            d[key].append(val)
        else:
            d[key] = [d[key], val]
    else:
        d[key] = val


def parse_cfg(path):
    """Line-based KSP CONFIG parser (braces on their own lines, the stock
    convention). Builds a block tree. Returns (root_type, root_fields,
    root_children) where each child is {'type', 'fields', 'children'}.
    None on read failure."""
    try:
        with open(path, encoding="utf-8-sig", errors="replace") as fh:
            text = fh.read()
    except OSError:
        return None
    root_type = None
    depth = 0
    root_fields = {}
    root_children = []
    stack = []
    pending = None
    for raw in text.splitlines():
        line = raw.strip()
        if not line:
            continue
        if re.fullmatch(r"[A-Za-z_]\w*", line):
            pending = line
            continue
        if line.startswith("{"):
            depth += 1
            if depth == 1:
                root_type = pending or root_type
            else:
                node = {
                    "type": pending or (stack[-1]["type"] if stack else "BLOCK"),
                    "fields": {},
                    "children": [],
                }
                (stack[-1]["children"] if stack else root_children).append(node)
                stack.append(node)
            pending = None
            continue
        if line.startswith("}"):
            if stack:
                stack.pop()
            depth -= 1
            pending = None
            continue
        m = re.match(r"([A-Za-z_][\w.]*)\s*=\s*(.*)$", line)
        if not m:
            continue
        key, val = m.group(1), m.group(2).strip()
        # Localization-bearing fields keep their raw form: the inline
        # "// ... = English" suffix is stripped later by english().
        if key in ("title", "description", "manufacturer", "tags"):
            stored = val
        else:
            stored = strip_comment(val).strip()
        if depth == 1:
            _set(root_fields, key, stored)
        elif stack:
            _set(stack[-1]["fields"], key, stored)
        pending = None
    return root_type, root_fields, root_children


def parse_parts(root):
    parts = []
    for dirpath, _, files in os.walk(root):
        for fn in files:
            if not fn.endswith(".cfg"):
                continue
            path = os.path.join(dirpath, fn)
            parsed = parse_cfg(path)
            if not parsed:
                continue
            root_type, fields, children = parsed
            if root_type != "PART" or "name" not in fields:
                continue
            mods = [
                c["fields"]["name"]
                for c in children
                if c["type"] == "MODULE" and c["fields"].get("name")
            ]
            resources = [c["fields"] for c in children if c["type"] == "RESOURCE"]
            # Full field sets for behavior modules — engine thrust curves,
            # propellant ratios, RCS thrust, etc. Nested blocks (e.g.
            # atmosphereCurve) ride along under "_blocks". This is the 1:1
            # modeling data; names alone are not enough.
            module_fields = {}
            for c in children:
                if c["type"] in ("MODULE", "RESOURCE") and c["fields"].get("name"):
                    entry = dict(c["fields"])
                    if c["children"]:
                        entry["_blocks"] = [
                            {"type": b["type"], "fields": b["fields"]}
                            for b in c["children"]
                        ]
                    module_fields[c["fields"]["name"]] = entry
            parts.append(
                {
                    "name": fields["name"],
                    "path": path.replace(os.sep, "/"),
                    "category": fields.get("category"),
                    "tech": fields.get("TechRequired"),
                    "cost": to_num(fields.get("cost")),
                    "entryCost": to_num(fields.get("entryCost")),
                    "mass": to_num(fields.get("mass")),
                    "maxTemp": to_num(fields.get("maxTemp")),
                    "emissiveConstant": to_num(fields.get("emissiveConstant")),
                    "title": english(fields.get("title")),
                    "modules": mods,
                    "module_fields": module_fields,
                    "resources": resources,
                }
            )
    parts.sort(key=lambda p: (p["category"] or "", p["name"]))
    return parts


def parse_techtree(path):
    """RD nodes + Parent-derived edges from TechTree.cfg."""
    with open(path, encoding="utf-8-sig", errors="replace") as fh:
        text = fh.read()
    depth = 0
    pending = None
    nodes = []
    cur_node = None
    cur_parent = None
    for raw in text.splitlines():
        line = raw.strip()
        if not line:
            continue
        if re.fullmatch(r"[A-Za-z_]\w*", line):
            pending = line
            continue
        if line.startswith("{"):
            depth += 1
            if depth == 2 and pending == "RDNode":
                cur_node = {}
                cur_parent = None
            elif depth == 3 and pending == "Parent" and cur_node is not None:
                cur_parent = {}
                cur_node.setdefault("parents", []).append(cur_parent)
            pending = None
            continue
        if line.startswith("}"):
            if depth == 2 and cur_node is not None and "id" in cur_node:
                nodes.append(cur_node)
                cur_node = None
            elif depth == 3:
                cur_parent = None
            depth -= 1
            pending = None
            continue
        m = re.match(r"([A-Za-z_]\w*)\s*=\s*(.*)", line)
        if m:
            k, v = m.group(1), strip_comment(m.group(2)).strip()
            if cur_parent is not None:
                cur_parent[k] = v
            elif cur_node is not None:
                cur_node[k] = v
    for n in nodes:
        for key in ("title", "description"):
            if key in n:
                n[key] = english(n[key])
        if "cost" in n:
            n["cost"] = to_num(n["cost"])
    edges = []
    for n in nodes:
        for p in n.get("parents", []):
            if "parentID" in p:
                edges.append({"from": n["id"], "to": p["parentID"]})
    return {"nodes": nodes, "edges": edges}


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else "game-data"
    outdir = "game-data-index"
    os.makedirs(outdir, exist_ok=True)

    parts = parse_parts(root)
    with open(os.path.join(outdir, "parts.json"), "w", encoding="utf-8") as fh:
        json.dump(parts, fh, indent=1)

    tt_path = os.path.join(root, "Squad", "Resources", "TechTree.cfg")
    if os.path.exists(tt_path):
        tt = parse_techtree(tt_path)
        with open(os.path.join(outdir, "techtree.json"), "w", encoding="utf-8") as fh:
            json.dump(tt, fh, indent=1)

    # --- summary ---
    cats = {}
    for p in parts:
        cats[p["category"] or "?"] = cats.get(p["category"] or "?", 0) + 1
    engines = sum(1 for p in parts if any(m.startswith("ModuleEngines") for m in p["modules"]))
    print(f"parts indexed: {len(parts)}")
    print(f"  by category: {dict(sorted(cats.items()))}")
    print(f"  parts with engine modules: {engines}")
    if os.path.exists(tt_path):
        print(f"tech nodes: {len(tt['nodes'])}, edges: {len(tt['edges'])}")
    # spot checks
    for name in ("noseCone", "liquidEngine2", "liquidEngine"):
        hit = next((p for p in parts if p["name"] == name), None)
        if hit:
            print(
                f"  spot {name}: cost={hit['cost']} mass={hit['mass']} "
                f"tech={hit['tech']} title={hit['title']!r}"
            )


if __name__ == "__main__":
    main()
#!/usr/bin/env python3
"""Extract textures from the KSP1 install's Unity asset bundles.

KSP1 ships its art in Unity 2019 .assets bundles under
C:/games/kerbal space program/KSP_x64_Data/. Planet surface maps are
named <Body>ScaledSpace<NNN> (Kerbin), NewMunSurfaceMap*, per-body PQS
terrain materials (KerbinCliff_Diffuse, MunCliff [Diffuse], ...),
GalaxyTex_* (skybox), plus UI/part-icon textures.

Usage:
  py tools/extract_textures.py <name-substring> [more-substrings...]
  py tools/extract_textures.py --list          # inventory all textures

Outputs PNGs into assets-extracted/ (gitignored; regenerable from the
install at any time).
"""
import os
import sys

import UnityPy

KSP_DATA = r"C:\games\kerbal space program\KSP_x64_Data"
OUT_DIR = "assets-extracted"


def iter_textures():
    """Yield (bundle_name, Texture2D) for every texture in every bundle."""
    import glob

    for path in sorted(glob.glob(os.path.join(KSP_DATA, "*.assets"))):
        try:
            env = UnityPy.load(path)
        except Exception:
            continue
        for obj in env.objects:
            if obj.type.name != "Texture2D":
                continue
            try:
                yield os.path.basename(path), obj.read()
            except Exception:
                continue


def main():
    args = sys.argv[1:]
    os.makedirs(OUT_DIR, exist_ok=True)
    if not args or args[0] == "--list":
        counts = {}
        for bundle, tex in iter_textures():
            counts[bundle] = counts.get(bundle, 0) + 1
        for bundle, n in sorted(counts.items(), key=lambda kv: -kv[1]):
            print(f"{bundle}: {n}")
        print(f"total: {sum(counts.values())}")
        return
    patterns = [a.lower() for a in args]
    found = 0
    for bundle, tex in iter_textures():
        name = tex.m_Name
        if not any(p in name.lower() for p in patterns):
            continue
        safe = name.replace("/", "_").replace(" ", "_")
        out = os.path.join(OUT_DIR, f"{safe}.png")
        try:
            tex.image.save(out)
            print(f"{bundle} :: {name} -> {out} ({tex.m_Width}x{tex.m_Height})")
            found += 1
        except Exception as e:
            print(f"FAIL {bundle} :: {name}: {e}")
    print(f"extracted {found}")


if __name__ == "__main__":
    main()
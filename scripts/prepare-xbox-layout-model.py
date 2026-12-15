#!/usr/bin/env python3
"""Builds apps/desktop/src/assets/models/xbox-layout.glb from the Sketchfab
glTF download of "Xbox Elite Controller" by Rusfort (CC BY 4.0,
https://sketchfab.com/3d-models/xbox-elite-controller-32aad0ff25f7446b8afe649ea3cc9e43).

The model file is not in the repository in its original form; this script
records exactly what NEXUS changed (the licence asks for changes to be
indicated):

  * the Xbox logo is removed: it was in the glow (emissive) texture on the
    Home button, which is dropped, and the "XBOX" wordmark at the top of the
    colour texture is painted over with the plastic colour around it;
  * the model is levelled (its face was tilted back 22 degrees), centred and
    scaled to 2 units wide, the shared frame of NEXUS's controller models
    (x right, y up, z out of the face); node transforms are baked in;
  * the D-pad, one disc in the file, is cut into four arms so each direction
    can light up and move on its own, and given a plain dark-metal material
    (the file shows a UV test grid there);
  * the glass of the face buttons is plain see-through (no transmission);
  * textures are reduced from 4096 to 2048 pixels and stored as JPEG.

Usage: python3 -I scripts/prepare-xbox-layout-model.py <unzipped download dir> <out.glb>
Needs numpy and Pillow.
"""

import io
import json
import math
import os
import struct
import sys

import numpy as np
from PIL import Image

TILT_DEG = 22.0  # the face's tilt (mean facing of the front shell), measured from the file
WIDTH = 2.0
TEXTURE_SIZE = 2048
# The "XBOX" wordmark in the 4096-pixel colour texture (rows, columns) and the flat plastic around it.
WORDMARK = (slice(100, 290), slice(2120, 2670))
WORDMARK_FILL = (26, 26, 26)
# Each D-pad arm is moved this far towards its own direction, so arms that
# touched in the file are separate pieces (findIslands welds within 1e-5).
DPAD_GAP = 1.5e-4

NAMES = {0: "controls", 1: "glass", 2: "lettering", 3: "body"}


def quat(q):
    x, y, z, w = q
    return np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ])


def local(n):
    if "matrix" in n:
        return np.array(n["matrix"], dtype=float).reshape(4, 4).T
    t = np.eye(4); t[:3, 3] = n.get("translation", [0, 0, 0])
    r = np.eye(4); r[:3, :3] = quat(n.get("rotation", [0, 0, 0, 1]))
    s = np.diag(list(n.get("scale", [1, 1, 1])) + [1])
    return t @ r @ s


def load(folder):
    j = json.load(open(os.path.join(folder, "scene.gltf")))
    bins = [open(os.path.join(folder, b["uri"]), "rb").read() for b in j["buffers"]]

    def acc(i):
        a = j["accessors"][i]; bv = j["bufferViews"][a["bufferView"]]
        n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
        dt = {5126: np.float32, 5125: np.uint32, 5123: np.uint16, 5121: np.uint8}[a["componentType"]]
        size = np.dtype(dt).itemsize
        stride = bv.get("byteStride") or n * size
        off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
        raw = np.frombuffer(bins[bv["buffer"]], dtype=np.uint8, count=stride * (a["count"] - 1) + n * size, offset=off)
        rows = np.lib.stride_tricks.as_strided(raw, shape=(a["count"], n * size), strides=(stride, 1))
        return np.ascontiguousarray(rows).view(dt).reshape(a["count"], n)

    prims = []

    def walk(i, parent, parent_name):
        n = j["nodes"][i]; world = parent @ local(n)
        if "mesh" in n:
            for p in j["meshes"][n["mesh"]]["primitives"]:
                at = p["attributes"]
                prims.append({
                    # Sketchfab puts each mesh under a node with the object's name.
                    "name": parent_name,
                    "material": p["material"],
                    "world": world,
                    "pos": acc(at["POSITION"]).astype(float),
                    "normal": acc(at["NORMAL"]).astype(float),
                    "tangent": acc(at["TANGENT"]).astype(float) if "TANGENT" in at else None,
                    "uv": acc(at["TEXCOORD_0"]).astype(np.float32),
                    "index": acc(p["indices"]).astype(np.int64).reshape(-1, 3),
                })
        for c in n.get("children", []):
            walk(c, world, n.get("name", f"node{i}"))

    for root in j["scenes"][0]["nodes"]:
        walk(root, np.eye(4), "")
    return j, prims


def level(prims):
    """Bakes node transforms and the levelling rotation; returns the frame's centre and scale."""
    a = math.radians(TILT_DEG)
    rx = np.array([[1, 0, 0], [0, math.cos(a), -math.sin(a)], [0, math.sin(a), math.cos(a)]])
    for p in prims:
        lin = p["world"][:3, :3]
        rot = lin / np.cbrt(np.linalg.det(lin))  # uniform scale only (checked below)
        assert np.allclose(rot @ rot.T, np.eye(3), atol=1e-4), f"{p['name']}: non-uniform scale"
        p["pos"] = (p["pos"] @ lin.T + p["world"][:3, 3]) @ rx.T
        p["normal"] = p["normal"] @ (rx @ rot).T
        if p["tangent"] is not None:
            p["tangent"][:, :3] = p["tangent"][:, :3] @ (rx @ rot).T
    lo = np.min([p["pos"].min(0) for p in prims], axis=0)
    hi = np.max([p["pos"].max(0) for p in prims], axis=0)
    centre = (lo + hi) / 2
    scale = WIDTH / (hi[0] - lo[0])
    for p in prims:
        p["pos"] = (p["pos"] - centre) * scale


def _clip(poly, n):
    """Keeps the part of a convex polygon (list of (position, normal)) where dot(n, xy) >= 0."""
    out = []
    for i in range(len(poly)):
        a, b = poly[i], poly[(i + 1) % len(poly)]
        da, db = n @ a[0][:2], n @ b[0][:2]
        if da >= 0:
            out.append(a)
        if (da >= 0) != (db >= 0):
            t = da / (da - db)
            out.append((a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])))
    return out


def split_dpad(p):
    """Cuts the D-pad disc into four arms (up, right, down, left) along its two diagonals."""
    pos, idx = p["pos"], p["index"]
    c = (pos.min(0) + pos.max(0)) / 2
    rel = pos - [c[0], c[1], 0]
    s = math.sqrt(0.5)
    # Each arm is the quarter between two diagonals: two half-planes through the centre.
    arms = [
        (np.array([s, s]), np.array([-s, s]), np.array([0, 1, 0.0])),     # up
        (np.array([s, s]), np.array([s, -s]), np.array([1, 0, 0.0])),     # right
        (np.array([-s, -s]), np.array([s, -s]), np.array([0, -1, 0.0])),  # down
        (np.array([-s, -s]), np.array([-s, s]), np.array([-1, 0, 0.0])),  # left
    ]
    out_pos, out_n, out_i = [], [], []
    for n1, n2, direction in arms:
        verts, tris = [], []
        for t in idx:
            poly = [(rel[v], p["normal"][v]) for v in t]
            poly = _clip(_clip(poly, n1), n2)
            if len(poly) < 3:
                continue
            base = len(verts)
            verts.extend(poly)
            tris.extend((base, base + k, base + k + 1) for k in range(1, len(poly) - 1))
        vp = np.array([v[0] for v in verts]) + [c[0], c[1], 0] + direction * DPAD_GAP
        vn = np.array([v[1] for v in verts])
        # Corners repeated per triangle are merged back (same position and normal).
        key = np.round(np.c_[vp * 1e6, vn * 1e4]).astype(np.int64)
        _, first, inv = np.unique(key, axis=0, return_index=True, return_inverse=True)
        tri = inv.ravel()[np.array(tris)]
        # Drop slivers the cut left with no area.
        a, b, d = vp[first][tri[:, 0]], vp[first][tri[:, 1]], vp[first][tri[:, 2]]
        tri = tri[np.linalg.norm(np.cross(b - a, d - a), axis=1) > 1e-12]
        base = sum(len(x) for x in out_pos)
        out_pos.append(vp[first]); out_n.append(vn[first]); out_i.append(tri + base)
    p["pos"] = np.concatenate(out_pos)
    p["normal"] = np.concatenate(out_n)
    p["index"] = np.concatenate(out_i)
    p["tangent"] = None
    p["uv"] = None
    p["material"] = "dpad"


def texture(folder, uri, *, paint_wordmark=False, quality=90):
    im = Image.open(os.path.join(folder, uri)).convert("RGB")
    if paint_wordmark:
        a = np.array(im)
        assert a.shape[:2] == (4096, 4096), "wordmark position is for the 4096-pixel texture"
        a[WORDMARK] = WORDMARK_FILL
        im = Image.fromarray(a)
    im = im.resize((TEXTURE_SIZE, TEXTURE_SIZE), Image.LANCZOS)
    buf = io.BytesIO()
    im.save(buf, "JPEG", quality=quality, optimize=True)
    return buf.getvalue()


def main(folder, out):
    j, prims = load(folder)
    level(prims)
    dpad = [p for p in prims if p["name"] == "Cylinder"]
    assert len(dpad) == 1, "expected the D-pad disc (node 'Cylinder')"
    split_dpad(dpad[0])

    bin_parts, views, accessors = [], [], []

    def add(data, target=None):
        off = sum(len(b) for b in bin_parts)
        bin_parts.append(data + b"\0" * (-len(data) % 4))
        v = {"buffer": 0, "byteOffset": off, "byteLength": len(data)}
        if target:
            v["target"] = target
        views.append(v)
        return len(views) - 1

    def accessor(arr, kind, target, minmax=False):
        arr = np.ascontiguousarray(arr)
        comp = {np.dtype(np.float32): 5126, np.dtype(np.uint32): 5125, np.dtype(np.uint16): 5123}[arr.dtype]
        a = {"bufferView": add(arr.tobytes(), target), "componentType": comp, "count": len(arr), "type": kind}
        if minmax:
            a["min"] = arr.min(0).tolist(); a["max"] = arr.max(0).tolist()
        accessors.append(a)
        return len(accessors) - 1

    # Materials: the file's, renamed, without the glow texture and transmission, plus the D-pad's.
    tex_uris = [img["uri"] for img in j["images"]]
    images = []
    for i, uri in enumerate(tex_uris):
        data = texture(folder, uri, paint_wordmark=uri.endswith("_baseColor.png"), quality=92 if "normal" in uri else 88)
        images.append({"bufferView": add(data), "mimeType": "image/jpeg", "name": os.path.splitext(os.path.basename(uri))[0] + ".jpg"})
    emissive_tex = {i for i, t in enumerate(j["textures"]) if "emissive" in tex_uris[t["source"]]}
    materials = []
    for k, m in enumerate(j["materials"]):
        m = json.loads(json.dumps(m))
        m["name"] = NAMES[k]
        assert m.get("emissiveTexture", {}).get("index", -1) in emissive_tex | {-1}
        for key in ("emissiveTexture", "emissiveFactor", "extensions"):
            m.pop(key, None)
        materials.append(m)
    materials.append({
        "name": "dpad",
        "pbrMetallicRoughness": {"baseColorFactor": [0.16, 0.16, 0.17, 1.0], "metallicFactor": 0.6, "roughnessFactor": 0.4},
    })
    mat_index = {m["name"]: i for i, m in enumerate(materials)}
    used_tex = sorted({t for m in materials for t in _textures_of(m)})
    tex_map = {t: n for n, t in enumerate(used_tex)}
    for m in materials:
        _remap_textures(m, tex_map)
    textures = [{"sampler": 0, "source": j["textures"][t]["source"]} for t in used_tex]
    used_images = sorted({t["source"] for t in textures})
    img_map = {s: n for n, s in enumerate(used_images)}
    for t in textures:
        t["source"] = img_map[t["source"]]
    images = [images[s] for s in used_images]

    meshes, nodes = [], []
    for p in prims:
        at = {
            "POSITION": accessor(p["pos"].astype(np.float32), "VEC3", 34962, minmax=True),
            "NORMAL": accessor((p["normal"] / np.linalg.norm(p["normal"], axis=1, keepdims=True)).astype(np.float32), "VEC3", 34962),
        }
        if p["tangent"] is not None:
            t = p["tangent"].copy(); t[:, :3] /= np.linalg.norm(t[:, :3], axis=1, keepdims=True)
            at["TANGENT"] = accessor(t.astype(np.float32), "VEC4", 34962)
        if p["uv"] is not None:
            at["TEXCOORD_0"] = accessor(p["uv"], "VEC2", 34962)
        idx = p["index"].ravel()
        idx = idx.astype(np.uint16 if idx.max() < 65536 else np.uint32)
        mat = p["material"] if isinstance(p["material"], str) else NAMES[p["material"]]
        prim = {"attributes": at, "indices": accessor(idx, "SCALAR", 34963), "material": mat_index[mat], "mode": 4}
        meshes.append({"name": p["name"], "primitives": [prim]})
        nodes.append({"name": p["name"], "mesh": len(meshes) - 1})

    extras = dict(j["asset"]["extras"])
    extras["changes"] = ("Xbox logo and wordmark removed; levelled, centred and scaled; D-pad split into four arms "
                         "and recoloured; glow texture and glass transmission removed; textures reduced to 2048 px JPEG (NEXUS)")
    gltf = {
        "asset": {"version": "2.0", "generator": "NEXUS scripts/prepare-xbox-layout-model.py", "extras": extras},
        "scene": 0,
        "scenes": [{"name": "Xbox-layout controller", "nodes": list(range(len(nodes)))}],
        "nodes": nodes, "meshes": meshes, "materials": materials,
        "textures": textures, "images": images, "samplers": j["samplers"],
        "accessors": accessors, "bufferViews": views,
    }
    blob = b"".join(bin_parts)
    gltf["buffers"] = [{"byteLength": len(blob)}]
    js = json.dumps(gltf, separators=(",", ":")).encode()
    js += b" " * (-len(js) % 4)
    total = 12 + 8 + len(js) + 8 + len(blob)
    with open(out, "wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, total))
        f.write(struct.pack("<I4s", len(js), b"JSON")); f.write(js)
        f.write(struct.pack("<I4s", len(blob), b"BIN\0")); f.write(blob)
    print(f"{out}: {total / 1e6:.2f} MB, {sum(len(p['index']) for p in prims)} triangles")


def _textures_of(m):
    for v in _texture_refs(m):
        yield v["index"]


def _texture_refs(m):
    pbr = m.get("pbrMetallicRoughness", {})
    for holder, key in ((pbr, "baseColorTexture"), (pbr, "metallicRoughnessTexture"), (m, "normalTexture"), (m, "occlusionTexture")):
        if key in holder:
            yield holder[key]


def _remap_textures(m, tex_map):
    for ref in _texture_refs(m):
        ref["index"] = tex_map[ref["index"]]


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])

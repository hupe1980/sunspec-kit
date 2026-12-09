#!/usr/bin/env python3
"""Reference results for tests/reference.rs, from pysunspec2.

For every model in definitions/json this builds a deterministic synthetic register image
(seeded values in each type's range, every fifth point at its not-implemented value, scale
factors in -3..=3, two instances of every repeating group) and decodes it with pysunspec2,
using *these* definitions so both decoders read the same layout. It writes one JSON file per
model to tests/fixtures/reference/. The output is deterministic: running it again is no diff.

    python3 -m venv .venv && .venv/bin/pip install pysunspec2==1.3.7
    .venv/bin/python -I scripts/reference.py

pysunspec2 is a reference for results only (no code of it is used by the crate).
"""

import json
import pathlib
import random
import struct
import sys

from sunspec2.modbus.client import SunSpecModbusClientModel

PYSUNSPEC2 = "1.3.7"
ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFS = ROOT / "definitions" / "json"
OUT = ROOT / "tests" / "fixtures" / "reference"

NOT_IMPLEMENTED = {
    "int16": [0x8000], "uint16": [0xFFFF], "count": [0xFFFF], "acc16": [0], "enum16": [0xFFFF],
    "bitfield16": [0xFFFF], "sunssf": [0x8000], "pad": [0x8000],
    "int32": [0x8000, 0], "uint32": [0xFFFF, 0xFFFF], "acc32": [0, 0], "enum32": [0xFFFF, 0xFFFF],
    "bitfield32": [0xFFFF, 0xFFFF], "ipaddr": [0, 0],
    "int64": [0x8000, 0, 0, 0], "uint64": [0xFFFF] * 4, "acc64": [0] * 4, "bitfield64": [0xFFFF] * 4,
    "float32": [0x7FC0, 0], "float64": [0x7FF8, 0, 0, 0], "ipv6addr": [0] * 8, "eui48": [0] * 4,
}


def words(value, n):
    """An unsigned integer as n big-endian registers, high word first."""
    return [(value >> (16 * (n - 1 - i))) & 0xFFFF for i in range(n)]


def value_for(p, rng):
    t, size = p["type"], p["size"]
    symbols = [s["value"] for s in p.get("symbols", [])]
    if t == "int16":
        return words(rng.randint(-32767, 32767) & 0xFFFF, 1)
    if t in ("uint16", "count"):
        return [rng.randint(0, 65534)]
    if t == "acc16":
        return [rng.randint(1, 65535)]
    if t in ("enum16", "enum32"):
        v = rng.choice(symbols) if symbols else rng.randint(0, 65534)
        return words(v, 1 if t == "enum16" else 2)
    if t == "bitfield16":
        return [rng.randint(0, 0x7FFF)]
    if t == "bitfield32":
        return words(rng.randint(0, 0x7FFFFFFF), 2)
    if t == "bitfield64":
        return words(rng.randint(0, 2**63 - 1), 4)
    if t == "pad":
        return [0x8000]
    if t == "raw16":
        return [rng.randint(0, 65535)]
    if t == "int32":
        return words(rng.randint(-(2**31 - 1), 2**31 - 1) & 0xFFFFFFFF, 2)
    if t == "uint32":
        return words(rng.randint(0, 2**32 - 2), 2)
    if t == "acc32":
        return words(rng.randint(1, 2**32 - 1), 2)
    if t == "ipaddr":
        return words(rng.randint(1, 2**32 - 1), 2)
    if t == "int64":
        return words(rng.randint(-(2**63 - 1), 2**63 - 1) & (2**64 - 1), 4)
    if t == "uint64":
        return words(rng.randint(0, 2**64 - 2), 4)
    if t == "acc64":
        return words(rng.randint(1, 2**63 - 1), 4)
    if t == "float32":
        b = struct.pack(">f", rng.uniform(-1e6, 1e6))
        return list(struct.unpack(">HH", b))
    if t == "float64":
        b = struct.pack(">d", rng.uniform(-1e9, 1e9))
        return list(struct.unpack(">HHHH", b))
    if t == "string":
        n = rng.randint(1, size * 2)
        text = "".join(rng.choice("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 -.") for _ in range(n))
        raw = text.strip().encode() or b"X"
        raw = raw.ljust(size * 2, b"\0")
        return list(struct.unpack(">" + "H" * size, raw))
    if t == "ipv6addr":
        return words(rng.randint(1, 2**128 - 1), 8)
    if t == "eui48":
        return words(rng.randint(1, 2**48 - 1), 4)
    raise ValueError(t)


def count_points(group):
    names = set()
    for g in group.get("groups", []):
        if isinstance(g.get("count"), str):
            names.add(g["count"])
        names |= count_points(g)
    return names


def build(model):
    mid = model["id"]
    rng = random.Random(mid)
    counts = count_points(model["group"])
    image = []
    nth = [0]

    def group(g, top):
        for p in g.get("points", []):
            name, t = p["name"], p["type"]
            if top and name == "ID":
                image.append(mid)
            elif top and name == "L":
                image.append(0)  # patched below
            elif top and name in counts:
                image.append(2)
            elif t == "sunssf":
                image.append(rng.randint(-3, 3) & 0xFFFF)
            else:
                nth[0] += 1
                if nth[0] % 5 == 0 and t in NOT_IMPLEMENTED:
                    image.extend(NOT_IMPLEMENTED[t])
                elif nth[0] % 5 == 0 and t == "string":
                    image.extend([0] * p["size"])
                else:
                    image.extend(value_for(p, rng))
        for c in g.get("groups", []):
            n = c.get("count", 1)
            if n == 0 or isinstance(n, str):
                n = 2
            for _ in range(n):
                group(c, False)

    group(model["group"], True)
    image[1] = len(image) - 2
    return image


def jsonable(v):
    if isinstance(v, float):
        return repr(v)  # exact text of the float
    if isinstance(v, dict):
        return {k: jsonable(x) for k, x in v.items()}
    if isinstance(v, list):
        return [jsonable(x) for x in v]
    return v


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for path in sorted(DEFS.glob("model_*.json")):
        model = json.loads(path.read_text())
        image = build(model)
        data = struct.pack(">" + "H" * len(image), *image)
        m = SunSpecModbusClientModel(model_id=model["id"], model_addr=40002, model_len=image[1],
                                     model_def=model, data=data, mb_device=None)
        try:
            values = m.get_dict(computed=True)
            error = m.error_info
        except Exception as e:  # recorded, investigated in tests/reference.rs
            values = m.get_dict(computed=False)
            error = f"{type(e).__name__}: {e}"
        for k in ("mid", "error", "model_id"):
            values.pop(k, None)
        out = {
            "model": model["id"],
            "address": 40002,
            "reference": f"pysunspec2 {PYSUNSPEC2}",
            "error": error,
            "words": image,
            "values": jsonable(values),
        }
        (OUT / f"model_{model['id']}.json").write_text(json.dumps(out, indent=None, sort_keys=False) + "\n")
    print(f"wrote {len(list(OUT.glob('*.json')))} files to {OUT.relative_to(ROOT)}", file=sys.stderr)


if __name__ == "__main__":
    main()

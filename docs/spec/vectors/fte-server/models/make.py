#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes a small model of each format that is read (docs/spec/fte-models.md).

Run it in this folder. The files are the same each time.
"""

import math
import struct
from pathlib import Path

HERE = Path(__file__).parent

# Four corners of a solid, and its sides.
PLACES = [(0.0, 0.0, 0.0), (8.0, 0.0, 0.0), (0.0, 8.0, 0.0), (0.0, 0.0, 16.0)]
SIDES = [(0, 1, 2), (0, 1, 3), (0, 2, 3), (1, 2, 3)]
TEXTURE = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.5, 0.5)]
# Three bones in a chain: name, parent, place from the parent, turn about an axis in degrees.
BONES = [
    ("root", -1, (0.0, 0.0, 4.0), (0.0, 0.0, 1.0), 30.0),
    ("arm", 0, (6.0, 0.0, 0.0), (0.0, 1.0, 0.0), 45.0),
    ("hand", 1, (5.0, 1.0, 0.0), (1.0, 0.0, 0.0), 60.0),
]
POSES = 4


def turn(axis, degrees):
    half = math.radians(degrees) / 2
    return tuple(part * math.sin(half) for part in axis) + (math.cos(half),)


def pose(n):
    """Where each bone is from its parent in the `n`th pose, and its turn."""
    moved = []
    for bone, (_, _, place, axis, degrees) in enumerate(BONES):
        x, y, z = place
        moved.append(((x + n, y, z - n * bone), turn(axis, degrees + 20.0 * n)))
    return moved


def matrix(place, quaternion):
    x, y, z, w = quaternion
    return [
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w), place[0]],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w), place[1]],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y), place[2]],
    ]


# Vertex 0 is pulled by the root alone, 1 by the arm, 2 by two bones, 3 by the hand.
PULLS = [[(0, 1.0)], [(1, 1.0)], [(0, 0.25), (1, 0.75)], [(2, 1.0)]]


def text(name, size):
    return name.encode().ljust(size, b"\0")


def quake():
    header = struct.pack("<4si3f3ff3f", b"IDPO", 6, 0.5, 0.5, 0.5, -1.0, -2.0, -3.0, 16.0, 0, 0, 0)
    header += struct.pack("<8if", 1, 8, 8, 4, 4, 5, 0, 8, 1.0)
    body = struct.pack("<i", 0) + bytes(range(64))
    for s, t in TEXTURE:
        body += struct.pack("<3i", 0, int(s * 7), int(t * 7))
    for side in SIDES:
        body += struct.pack("<4i", 1, *side)

    def frame(n, name):
        points = [bytes([int(x) + n, int(y), int(z), 5 * n]) for x, y, z in PLACES]
        return bytes([0, 0, 0, 0, 255, 255, 255, 0]) + text(name, 16) + b"".join(points)

    for n, name in enumerate(["stand1", "stand2", "run1"]):
        body += struct.pack("<i", 0) + frame(n, name)
    for first, count in [(3, 2), (5, 3)]:
        body += struct.pack("<2i", 1, count) + bytes([0, 0, 0, 0, 255, 255, 255, 0])
        body += b"".join(struct.pack("<f", 0.2 * (n + 1)) for n in range(count))
        body += b"".join(frame(first + n, f"group{first}_{n}") for n in range(count))
    return header + body


def iqm():
    strings, offsets = b"\0", {}
    for name in ["mesh", "models/skin.tga", *[bone[0] for bone in BONES], "walk", "wave",
                 "FTE_EVENT", "footstep", "clap", "FTE_MESH"]:
        offsets[name] = len(strings)
        strings += name.encode() + b"\0"
    strings = strings.ljust(len(strings) + 3 & ~3, b"\0")

    base = pose(0)
    joints = b""
    for (name, parent, *_), (place, quaternion) in zip(BONES, base):
        joints += struct.pack("<Ii10f", offsets[name], parent, *place, *quaternion, 1, 1, 1)
    all_poses = [[(*place, *quaternion, 1.0, 1.0, 1.0) for place, quaternion in pose(n)]
                 for n in range(POSES)]
    channels, moved = b"", []
    for bone in range(len(BONES)):
        low, scale, mask = [], [], 0
        for part in range(10):
            values = [one[bone][part] for one in all_poses]
            low.append(min(values))
            scale.append((max(values) - min(values)) / 65535)
            if scale[-1]:
                mask |= 1 << part
                moved.append((bone, part, low[-1], scale[-1]))
        channels += struct.pack("<iI20f", BONES[bone][1], mask, *low, *scale)
    frames = b"".join(
        struct.pack("<H", round((one[bone][part] - low) / scale))
        for one in all_poses for bone, part, low, scale in moved
    )
    frames = frames.ljust(len(frames) + 3 & ~3, b"\0")
    animations = struct.pack("<IIIfI", offsets["walk"], 0, 3, 10.0, 1)
    animations += struct.pack("<IIIfI", offsets["wave"], 2, 2, 5.0, 0)
    places = b"".join(struct.pack("<3f", *place) for place in PLACES)
    texture = b"".join(struct.pack("<2f", *place) for place in TEXTURE)
    bones, weights = b"", b""
    for pulls in PULLS:
        pulls = pulls + [(0, 0.0)] * (4 - len(pulls))
        bones += bytes(bone for bone, _ in pulls)
        weights += bytes(round(weight * 255) for _, weight in pulls)
    sides = b"".join(struct.pack("<3I", *side) for side in SIDES)
    mesh = struct.pack("<6I", offsets["mesh"], offsets["models/skin.tga"], 0, 4, 0, 4)
    events = struct.pack("<IfiI", 0, 0.1, 5004, offsets["footstep"])
    events += struct.pack("<IfiI", 1, 0.25, 7, offsets["clap"])
    events += struct.pack("<IfiI", 0, 0.05, 1, offsets["clap"])
    more = struct.pack("<5I2f", 0x02000000, 0, 9, 1, 2, 0.0, 0.0)

    start, body = 124, b""

    def add(part):
        nonlocal body
        at = start + len(body)
        body += part
        return at

    at = {name: add(part) for name, part in [
        ("strings", strings), ("mesh", mesh), ("places", places), ("texture", texture),
        ("bones", bones), ("weights", weights), ("sides", sides), ("joints", joints),
        ("channels", channels), ("animations", animations), ("frames", frames),
        ("events", events), ("more", more)]}
    arrays = b"".join(struct.pack("<5I", kind, 0, form, size, at[name]) for kind, form, size, name
                      in [(0, 7, 3, "places"), (1, 7, 2, "texture"), (4, 1, 4, "bones"),
                          (5, 1, 4, "weights")])
    arrays_at = add(arrays)
    parts_at = start + len(body)
    add(struct.pack("<4I", offsets["FTE_EVENT"], len(events), at["events"], parts_at + 16))
    add(struct.pack("<4I", offsets["FTE_MESH"], len(more), at["more"], 0))
    header = b"INTERQUAKEMODEL\0" + struct.pack(
        "<27I", 2, start + len(body), 0, len(strings), at["strings"], 1, at["mesh"], 4, 4,
        arrays_at, 4, at["sides"], 0, 3, at["joints"], 3, at["channels"], 2, at["animations"],
        POSES, len(moved), at["frames"], 0, 0, 0, 2, parts_at)
    return header + body


def half_life():
    angles = [(0.1, 0.2, 0.5), (0.0, 0.7, 0.3), (0.9, 0.0, 0.0)]
    bones = b""
    for n, (name, parent, place, *_) in enumerate(BONES):
        controllers = [-1, -1, -1, -1, -1, 0 if n == 1 else -1]
        bones += text(name, 32) + struct.pack("<2i6i", parent, 0, *controllers)
        bones += struct.pack("<12f", *place, *angles[n], 0.5, 0.5, 0.5, 0.01, 0.01, 0.01)
    controllers = struct.pack("<2i2f2i", 1, 0x20, -30.0, 30.0, 0, 0)
    boxes = b"".join(struct.pack("<2i6f", n, n + 1, -2.0, -2.0, -2.0, 2.0, 2.0, 2.0) for n in range(3))
    attachments = text("muzzle", 32) + struct.pack("<2i12f", 0, 2, 3.0, 0.5, 1.0, *[0.0] * 9)
    attachments += text("", 32) + struct.pack("<2i12f", 0, 0, 0.0, 0.0, 9.0, *[0.0] * 9)

    def tracks(ways, moves):
        """For each way and bone, six lists of values that a run holds, or None."""
        out = b""
        size = ways * len(BONES) * 12
        for way in range(ways):
            for bone in range(len(BONES)):
                record = way * len(BONES) + bone
                offsets = []
                for part in range(6):
                    values = moves(way, bone, part)
                    if values is None:
                        offsets.append(0)
                        continue
                    offsets.append(size + len(out) - record * 12)
                    for own, total in values:
                        out += struct.pack("<2B", len(own), total)
                        out += b"".join(struct.pack("<h", value) for value in own)
                tables[record] = struct.pack("<6H", *offsets)
        return b"".join(tables[n] for n in range(ways * len(BONES))) + out

    tables = {}

    def walk(_way, bone, part):
        if part == 0:
            return [([bone, 4, 9], 3), ([12], 2)]
        return [([10, 30, 50, 70, 90], 5)] if part == 5 else None

    def aim(way, bone, part):
        return [([20 * way - 40, 20 * way - 10], 2)] if part == 3 + bone else None

    sequences = [("walk", 10.0, 1, 3, 2, 5, 1, walk), ("aim", 5.0, 0, 28, 1, 2, 3, aim),
                 ("aim4", 5.0, 0, 28, 3, 2, 4, aim), ("aim9", 5.0, 0, 29, 1, 2, 9, aim)]
    at, body = 244, b""

    def add(part):
        nonlocal body
        where = at + len(body)
        body += part + b"\0" * (-len(part) % 4)
        return where

    where = {"bones": add(bones), "controllers": add(controllers), "boxes": add(boxes),
             "attachments": add(attachments)}
    events = add(struct.pack("<3i", 2, 5001, 0) + text("21", 64)
                 + struct.pack("<3i", 4, 1004, 0) + text("weapons/reload.wav", 64))
    records = b""
    for name, rate, loops, action, weight, poses, ways, moves in sequences:
        tables.clear()
        data = add(tracks(ways, moves))
        record = text(name, 32) + struct.pack("<f3i", rate, loops, action, weight)
        record += struct.pack("<2i", 2 if name == "walk" else 0, events)
        record += struct.pack("<i", poses) + b"\0" * 60 + struct.pack("<2i", ways, data)
        records += record + b"\0" * 28 + struct.pack("<5i", 0, 0, 0, 0, 0)
    where["sequences"] = add(records)
    where["groups"] = add(text("default", 32) + text("", 64) + struct.pack("<2i", 0, 0))
    picture = add(bytes(range(64)) + bytes(n % 256 for n in range(768)))
    where["textures"] = add(text("skin.bmp", 64) + struct.pack("<4i", 0, 8, 8, picture))
    where["skins"] = add(struct.pack("<H", 0))
    corner = lambda n: struct.pack("<4H", n, 0, *[int(part * 7) for part in TEXTURE[n]])
    commands = add(struct.pack("<h", 4) + b"".join(corner(n) for n in range(4))
                   + struct.pack("<h", -3) + b"".join(corner(n) for n in (0, 1, 3))
                   + struct.pack("<h", 0))
    mesh = add(struct.pack("<5i", 3, commands, 0, 1, 0))
    carried, points = add(bytes([0, 1, 1, 2])), add(b"".join(struct.pack("<3f", *p) for p in PLACES))
    normals = add(struct.pack("<3f", 0.0, 0.0, 1.0))
    choice = add(text("solid", 64) + struct.pack("<if", 0, 16.0)
                 + struct.pack("<10i", 1, mesh, 4, carried, points, 1, 0, normals, 0, 0))
    where["parts"] = add(text("body", 64) + struct.pack("<3i", 1, 1, choice))
    header = b"IDST" + struct.pack("<i", 10) + text("half-life", 64)
    header += struct.pack("<i15fi", at + len(body), *[0.0] * 15, 0)
    for name, count in [("bones", 3), ("controllers", 1), ("boxes", 3), ("sequences", 4),
                        ("groups", 1), ("textures", 1)]:
        header += struct.pack("<2i", count, where[name])
    header += struct.pack("<4i", 0, 1, 1, where["skins"])
    header += struct.pack("<4i", 1, where["parts"], 2, where["attachments"]) + b"\0" * 24
    assert len(header) == at
    return header + body


def solid():
    """An IQM model without bones, which can stand as a part of the map."""
    strings = b"\0mesh\0models/solid\0\0\0"
    places = b"".join(struct.pack("<3f", *place) for place in PLACES)
    texture = b"".join(struct.pack("<2f", *place) for place in TEXTURE)
    sides = b"".join(struct.pack("<3I", *side) for side in SIDES)
    mesh = struct.pack("<6I", 1, 6, 0, 4, 0, 4)
    at, body = [], b""
    for part in [strings, mesh, places, texture, sides]:
        at.append(124 + len(body))
        body += part
    arrays_at = 124 + len(body)
    body += struct.pack("<10I", 0, 0, 7, 3, at[2], 1, 0, 7, 2, at[3])
    header = struct.pack("<27I", 2, 124 + len(body), 0, len(strings), at[0], 1, at[1], 2, 4,
                         arrays_at, 4, at[4], *[0] * 15)
    return b"INTERQUAKEMODEL\0" + header + body


def main():
    files = {
        "quake.mdl": quake(),
        "quake.mdl.events": b"0 0 11 first\n3 1 12 \"in a group\"\n99 0 1 nowhere\n",
        "grouped.mdl": quake(),
        "grouped.mdl.framegroups": b"0 3 5 1 walk 7 2\n3,0,9 4 2 0\n1 1 1 0 alone 7 1\n",
        "bones.iqm": iqm(),
        "json.iqm": iqm(),
        "json.iqm.framegroups": b'{"framegroups":[{"name":"nod","firstpose":0,"numposes":3,'
        b'"fps":4,"loop":true,"action":3,"actionweight":1,"events":[{"pose":1,"code":21,'
        b'"value":"nodded"}]},{"firstpose":1,"numposes":2,"fps":0}]}\n',
        "solid.iqm": solid(),
        "life.mdl": half_life(),
    }
    for name, data in files.items():
        (HERE / name).write_bytes(data)


if __name__ == "__main__":
    main()

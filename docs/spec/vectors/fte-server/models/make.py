#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes a small model of each format that FTEQW reads (docs/spec/fte-models.md).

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


def times(outer, inner):
    rows = [[sum(outer[r][k] * inner[k][c] for k in range(3)) for c in range(4)] for r in range(3)]
    for r in range(3):
        rows[r][3] += outer[r][3]
    return rows


def absolute(relative):
    found = []
    for (_, parent, *_), (place, quaternion) in zip(BONES, relative):
        own = matrix(place, quaternion)
        found.append(own if parent < 0 else times(found[parent], own))
    return found


def turn_of(rows):
    """The turn of a matrix, with its last part not under 0."""
    w = math.sqrt(max(0.0, 1 + rows[0][0] + rows[1][1] + rows[2][2])) / 2
    return (
        (rows[2][1] - rows[1][2]) / (4 * w),
        (rows[0][2] - rows[2][0]) / (4 * w),
        (rows[1][0] - rows[0][1]) / (4 * w),
        w,
    )


def from_bone(rows, point):
    """A point as a bone sees it."""
    apart = [point[r] - rows[r][3] for r in range(3)]
    return tuple(sum(rows[r][c] * apart[r] for r in range(3)) for c in range(3))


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


def packed_frame(n, name):
    points = b"".join(bytes([int(x) + n, int(y), int(z), 3 * n]) for x, y, z in PLACES)
    return struct.pack("<6f", 1.0, 1.0, 0.5, -4.0, -4.0, -1.0) + text(name, 16) + points


def quake2():
    frames = [packed_frame(n, name) for n, name in enumerate(["walk1", "walk2", "walk3", "die"])]
    skins = text("models/pics\\old/../red.pcx", 64)
    places = b"".join(struct.pack("<2h", int(s * 15), int(t * 15)) for s, t in TEXTURE)
    sides = b"".join(struct.pack("<6H", *side, *side) for side in SIDES)
    at = [68]
    for part in [skins, places, sides, b"".join(frames)]:
        at.append(at[-1] + len(part))
    header = struct.pack("<4s7i", b"IDP2", 8, 16, 16, len(frames[0]), 1, 4, 4)
    header += struct.pack("<9i", 4, 0, len(frames), at[0], at[1], at[2], at[3], at[4], at[4])
    return header + skins + places + sides + b"".join(frames)


def kingpin():
    frames = [packed_frame(n, name) for n, name in enumerate(["idle", "aim", "fire"])]
    skins = text("models/blue.tga", 64)
    corner = lambda n: struct.pack("<2fi", *TEXTURE[n], n)
    commands = struct.pack("<2i", 4, 0) + b"".join(corner(n) for n in range(4))
    commands += struct.pack("<2i", -4, 1) + b"".join(corner(n) for n in (3, 2, 1, 0))
    commands += struct.pack("<i", 0)
    at = [92]
    for part in [skins, b"".join(frames), commands]:
        at.append(at[-1] + len(part))
    header = struct.pack("<4s6i", b"IDPX", 4, 16, 16, len(frames[0]), 1, 4)
    header += struct.pack("<6i", 4, len(commands) // 4, len(frames), 0, 0, 2)
    header += struct.pack("<10i", at[0], at[1], at[1], at[2], *[at[3]] * 6)
    return header + skins + b"".join(frames) + commands


def quake3():
    names, frames = ["tag_head", "tag_weapon"], 3
    tags = b""
    for frame in range(frames):
        for n, name in enumerate(names):
            rows = matrix((frame * 4.0, n * 2.0, 10.0), turn((0, 0, 1), 30.0 * frame + 45.0 * n))
            tags += text(name, 64) + struct.pack("<3f", *[row[3] for row in rows])
            tags += b"".join(struct.pack("<3f", *row[:3]) for row in rows)
    boxes = struct.pack("<10f16s", *[0.0] * 9, 16.0, b"") * frames
    sides = b"".join(struct.pack("<3i", *side) for side in SIDES)
    shaders = text("models/head.tga", 64) + struct.pack("<i", 0)
    places = b"".join(struct.pack("<2f", *place) for place in TEXTURE)
    points = b""
    for frame in range(frames):
        for n, (x, y, z) in enumerate(PLACES):
            points += struct.pack("<3h2B", *[int(p * 64) for p in (x + frame, y, z)], n * 20, 64)
    at = [108]
    for part in [sides, shaders, places, points]:
        at.append(at[-1] + len(part))
    surface = b"IDP3" + text("h_head_1", 64)
    surface += struct.pack("<10i", 0, frames, 1, 4, 4, at[0], at[1], at[2], at[3], at[4])
    surface += sides + shaders + places + points
    at = [108, 108 + len(boxes), 108 + len(boxes) + len(tags)]
    header = b"IDP3" + struct.pack("<i", 15) + text("quake3", 64)
    header += struct.pack("<9i", 0, frames, len(names), 1, 0, *at, at[2] + len(surface))
    return header + boxes + tags + surface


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


def zymotic():
    bones = b"".join(text(name, 32) + struct.pack(">2i", 0, parent) for name, parent, *_ in BONES)
    poses = b"".join(struct.pack(">12f", *sum(matrix(*bone), []))
                     for n in range(POSES) for bone in pose(n))
    scenes = b""
    for name, rate, flags, first, count in [("walk", 10.0, 0, 0, 3), ("wave", 4.0, 1, 2, 2)]:
        scenes += text(name, 32) + struct.pack(">8f3i", *[0.0] * 7, rate, flags, first, count)
    base = absolute(pose(0))
    # FTE makes room for the bones by how many pulls there are, so each one is there six times.
    several = [pulls * 6 for pulls in PULLS]
    counts = b"".join(struct.pack(">i", len(pulls)) for pulls in several)
    pulls = b"".join(struct.pack(">i3f", bone, *from_bone(base[bone], place))
                     for place, bones_of in zip(PLACES, several) for bone, _ in bones_of)
    texture = b"".join(struct.pack(">2f", *place) for place in TEXTURE)
    sides = struct.pack(">i", 4) + b"".join(struct.pack(">3i", *side) for side in SIDES)
    names = text("models/zym.tga", 32)
    at, lumps, body = 12 + 4 * 14 + 8 * 10, b"", b""
    for part in [scenes, poses, bones, counts, pulls, texture, sides, names, b"", b""]:
        lumps += struct.pack(">2i", at + len(body), len(part))
        body += part
    header = b"ZYMOTICMODEL" + struct.pack(">2i7f5i", 1, at + len(body), -8.0, -8.0, 0.0, 8.0, 8.0,
                                           16.0, 20.0, 4, 4, 1, 3, 2)
    return header + lumps + body


def darkplaces():
    bones = b"".join(text(name, 32) + struct.pack(">2i", parent, 0) for name, parent, *_ in BONES)
    base = absolute(pose(0))
    vertices = b""
    for place, pulls in zip(PLACES, PULLS):
        vertices += struct.pack(">i", len(pulls))
        for bone, weight in pulls:
            seen = [part * weight for part in from_bone(base[bone], place)]
            vertices += struct.pack(">7fi", *seen, weight, 0.0, 0.0, weight, bone)
    texture = b"".join(struct.pack(">2f", *place) for place in TEXTURE)
    sides = b"".join(struct.pack(">3i", *side) for side in SIDES)
    poses = [b"".join(struct.pack(">12f", *sum(matrix(*bone), [])) for bone in pose(n))
             for n in range(POSES)]
    header_size = 16 + 4 * 16
    bones_at = header_size
    meshes_at = bones_at + len(bones)
    frames_at = meshes_at + 56
    data_at = frames_at + 68 * POSES
    at = [data_at, data_at + len(vertices)]
    at.append(at[-1] + len(texture))
    at.append(at[-1] + len(sides))
    mesh = text("models/dpm.tga", 32) + struct.pack(">6i", 4, 4, at[0], at[1], at[2], 0)
    frames = b""
    for n in range(POSES):
        frames += text(f"pose{n}", 32) + struct.pack(">8fi", *[0.0] * 8, at[3] + n * len(poses[0]))
    size = at[3] + sum(map(len, poses))
    header = text("DARKPLACESMODEL", 16) + struct.pack(
        ">2i8f6i", 2, size, -8.0, -8.0, 0.0, 8.0, 8.0, 16.0, 12.0, 20.0, 3, 1, POSES, bones_at,
        meshes_at, frames_at)
    return header + bones + mesh + frames + vertices + texture + sides + b"".join(poses)


def chunk(name, size, records):
    return text(name, 20) + struct.pack("<3i", 1999801, size, len(records)) + b"".join(records)


def unreal_turn(n, quaternion):
    x, y, z, w = quaternion
    return (x, -y, z, w) if n == 0 else (-x, -y, -z, w)


def unreal_bones(parents):
    records = []
    for n, ((name, parent, *_), (place, quaternion)) in enumerate(zip(BONES, pose(0))):
        record = name.encode().ljust(64, b" ")
        record += struct.pack("<3i", 0, 0, max(parent, 0) if parents else 0)
        records.append(record + struct.pack("<11f", *unreal_turn(n, quaternion), *place, *[0.0] * 4))
    return records


def unreal():
    corners = [struct.pack("<2H2f2H", n, 0, *place, 0, 0)[:16] for n, place in enumerate(TEXTURE)]
    sides = [struct.pack("<3H2BI", *side, 0, 0, 1) for side in SIDES]
    weights = [struct.pack("<f2i", weight, n, bone)
               for n, pulls in enumerate(PULLS) for bone, weight in pulls]
    mesh = chunk("ACTRHEAD", 0, []) + chunk("PNTS0000", 12, [struct.pack("<3f", *p) for p in PLACES])
    mesh += chunk("VTXW0000", 16, corners) + chunk("FACE0000", 12, sides)
    mesh += chunk("MATT0000", 88, [text("models/psk", 88)])
    mesh += chunk("REFSKELT", 120, unreal_bones(True)) + chunk("RAWWEIGHTS", 12, weights)
    keys = [struct.pack("<8f", *place, *unreal_turn(n, quaternion), 1.0)
            for one in range(POSES) for n, (place, quaternion) in enumerate(pose(one))]
    actions = []
    for name, rate, first, count in [("walk", 10.0, 0, 3), ("wave", 4.0, 2, 2)]:
        record = text(name, 64) + text("none", 64) + struct.pack("<6i", 3, 0, 0, 0, 0, 0)
        actions.append(record + struct.pack("<f3i", rate, 0, first, count))
    moves = chunk("ANIMHEAD", 0, []) + chunk("BONENAMES", 120, unreal_bones(False))
    return mesh, moves + chunk("ANIMINFO", 168, actions) + chunk("ANIMKEYS", 32, keys)


def number(value):
    return f"{value:.6f}"


def doom_bone(place, quaternion):
    sign = -1.0 if quaternion[3] > 0 else 1.0
    place = " ".join(map(number, place))
    return f"( {place} ) ( {' '.join(number(sign * part) for part in quaternion[:3])} )"


def doom():
    base = absolute(pose(0))
    mesh = 'MD5Version 10\ncommandline "made by make.py"\n\nnumJoints 3\nnumMeshes 1\n\njoints {\n'
    for (name, parent, *_), rows in zip(BONES, base):
        place = [row[3] for row in rows]
        mesh += f'\t"{name}" {parent} {doom_bone(place, turn_of(rows))}\n'
    mesh += '}\n\nmesh {\n\tshader "models/doom"\n\n\tnumverts 4\n'
    first, weights = 0, []
    for n, (place, pulls) in enumerate(zip(PLACES, PULLS)):
        s, t = map(number, TEXTURE[n])
        mesh += f"\tvert {n} ( {s} {t} ) {first} {len(pulls)}\n"
        first += len(pulls)
        for bone, weight in pulls:
            seen = " ".join(map(number, from_bone(base[bone], place)))
            weights.append(f"{bone} {number(weight)} ( {seen} )")
    mesh += "\n\tnumtris 4\n"
    mesh += "".join(f"\ttri {n} {a} {b} {c}\n" for n, (a, b, c) in enumerate(SIDES))
    mesh += f"\n\tnumweights {len(weights)}\n"
    mesh += "".join(f"\tweight {n} {weight}\n" for n, weight in enumerate(weights)) + "}\n"

    moves = f'MD5Version 10\ncommandline ""\n\nnumFrames {POSES}\nnumJoints 3\nframeRate 8\n'
    moves += "numAnimatedComponents 12\n\nhierarchy {\n"
    for n, (name, parent, *_) in enumerate(BONES):
        moves += f'\t"{name}" {parent} {[63, 1, 28][n]} {[0, 6, 7][n]}\n'
    moves += "}\n\nbounds {\n"
    moves += "\t( -9.5 -8.5 0 ) ( 9.5 8.5 20.5 )\n" * POSES + "}\n\nbaseframe {\n"
    moves += "".join(f"\t{doom_bone(*bone)}\n" for bone in pose(0)) + "}\n"
    for n in range(POSES):
        parts = []
        for place, quaternion in pose(n):
            sign = -1.0 if quaternion[3] > 0 else 1.0
            parts.append([*place, *[sign * part for part in quaternion[:3]]])
        numbers = parts[0] + parts[1][:1] + parts[2][2:5] + [0.0, 0.0]
        moves += f"\nframe {n} {{\n\t{' '.join(map(number, numbers))}\n}}\n"
    external = "EXTERNALANIM\nmodel models/doom.md5mesh\ngroup models/moves.md5anim\n"
    external += "clampgroup models/moves.md5anim\nframes models/moves.md5anim\n"
    return mesh, moves, external


def wavefront():
    lines = ["# made by make.py", "o solid"]
    lines += [f"v {x:g} {y:g} {z:g}" for x, y, z in PLACES]
    lines += [f"vt {s:g} {t:g}" for s, t in TEXTURE] + ["vn 0 0 1", "usemtl models/obj"]
    lines += ["f " + " ".join(f"{n + 1}/{n + 1}/1" for n in side) for side in SIDES]
    return "\n".join(lines) + "\n"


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


def main():
    mesh, moves = unreal()
    doom_mesh, doom_moves, external = doom()
    files = {
        "quake.mdl": quake(),
        "quake.mdl.events": b"0 0 11 first\n3 1 12 \"in a group\"\n99 0 1 nowhere\n",
        "quake2.md2": quake2(),
        "quake2.md2.framegroups": b"0 3 5 1 walk 7 2\n3,0,9 4 2 0\n1 1 1 0 alone 7 1\n",
        "kingpin.mdl": kingpin(),
        "quake3.md3": quake3(),
        "quake3.md3.framegroups": b'{"framegroups":[{"name":"nod","firstpose":0,"numposes":3,'
        b'"fps":4,"loop":true,"action":3,"actionweight":1,"events":[{"pose":1,"code":21,'
        b'"value":"nodded"}]},{"poses":[2,0],"fps":0}]}\n',
        "bones.iqm": iqm(),
        "bones.zym": zymotic(),
        "bones.dpm": darkplaces(),
        "bones.psk": mesh,
        "bones.psa": moves,
        "doom.md5mesh": doom_mesh.encode(),
        "doom.md5anim": doom_moves.encode(),
        "moves.md5anim": doom_moves.encode(),
        "external.md5": external.encode(),
        "solid.obj": wavefront().encode(),
        "life.mdl": half_life(),
    }
    for name, data in files.items():
        (HERE / name).write_bytes(data)


if __name__ == "__main__":
    main()

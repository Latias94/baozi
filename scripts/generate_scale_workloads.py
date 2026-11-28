"""Write the same deterministic tiled triangle grid in each scale benchmark format."""

from __future__ import annotations

import argparse
import json
from math import sqrt
from pathlib import Path
from struct import Struct, pack


SIDE = 50
ROW = SIDE + 1
TILE_COLUMNS = 20
HEIGHT = 0.015625
TRIANGLES_PER_TILE = 2 * SIDE * SIDE
VERTICES_PER_TILE = ROW * ROW
SCALES = (100_000, 500_000, 1_000_000)
TRIANGLES = tuple(
    triangle
    for a in range(SIDE * ROW)
    if a % ROW < SIDE
    for triangle in ((a, a + 1, a + ROW + 1), (a, a + ROW + 1, a + ROW))
)
XYZ = Struct("<3f")
GLB_TRIANGLE = Struct("<3H")
PLY_TRIANGLE = Struct("<B3I")
STL_FACET = Struct("<12fH")


def points(tile: int):
    base_x = (tile % TILE_COLUMNS) * ROW
    base_y = (tile // TILE_COLUMNS) * ROW
    return [
        (base_x + x, base_y + y, HEIGHT if (x + y) % 2 else 0)
        for y in range(ROW)
        for x in range(ROW)
    ]


def write_glb(path: Path, tiles: int) -> None:
    data = bytearray()
    document = {
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": list(range(tiles))}],
        "accessors": [], "bufferViews": [], "nodes": [], "meshes": [],
    }
    index_bytes = b"".join(GLB_TRIANGLE.pack(*triangle) for triangle in TRIANGLES)
    for tile in range(tiles):
        vertices = points(tile)
        position_bytes = b"".join(XYZ.pack(*position) for position in vertices)
        position_view = len(document["bufferViews"])
        for payload, target in ((position_bytes, 34962), (index_bytes, 34963)):
            document["bufferViews"].append({
                "buffer": 0, "byteOffset": len(data), "byteLength": len(payload), "target": target,
            })
            data.extend(payload)
        position_accessor = len(document["accessors"])
        document["accessors"].extend([
            {"bufferView": position_view, "componentType": 5126, "count": VERTICES_PER_TILE,
             "type": "VEC3", "min": vertices[0], "max": (*vertices[-1][:2], HEIGHT)},
            {"bufferView": position_view + 1, "componentType": 5123,
             "count": 3 * TRIANGLES_PER_TILE, "type": "SCALAR"},
        ])
        name = f"Tile_{tile}"
        document["nodes"].append({"name": name, "mesh": tile})
        document["meshes"].append({"name": name, "primitives": [
            {"attributes": {"POSITION": position_accessor}, "indices": position_accessor + 1},
        ]})
    document["buffers"] = [{"byteLength": len(data)}]
    header = json.dumps(document, separators=(",", ":")).encode("ascii")
    header += b" " * (-len(header) % 4)
    with path.open("wb") as stream:
        stream.write(pack("<4sII", b"glTF", 2, 28 + len(header) + len(data)))
        stream.write(pack("<I4s", len(header), b"JSON"))
        stream.write(header)
        stream.write(pack("<I4s", len(data), b"BIN\0"))
        stream.write(data)


def write_fbx(path: Path, tiles: int) -> None:
    indices = ",".join(f"{a},{b},{-c - 1}" for a, b, c in TRIANGLES)
    with path.open("w", encoding="ascii", newline="\n") as stream:
        stream.write('''; FBX 7.4.0 project file
FBXHeaderExtension: {
    FBXHeaderVersion: 1003
    FBXVersion: 7400
}
GlobalSettings: {
    Version: 1000
    Properties70: {
        P: "UpAxis", "int", "Integer", "", 1
        P: "UpAxisSign", "int", "Integer", "", 1
        P: "FrontAxis", "int", "Integer", "", 2
        P: "FrontAxisSign", "int", "Integer", "", 1
        P: "CoordAxis", "int", "Integer", "", 0
        P: "CoordAxisSign", "int", "Integer", "", 1
        P: "UnitScaleFactor", "double", "Number", "", 100
    }
}
Objects: {
''')
        for tile in range(tiles):
            geometry, model = 2 * tile + 1, 2 * tile + 2
            vertices = ",".join(f"{x},{y},{z}" for x, y, z in points(tile))
            stream.write(f'''    Geometry: {geometry}, "Geometry::Tile_{tile}", "Mesh" {{
        Vertices: *{3 * VERTICES_PER_TILE} {{ a: {vertices} }}
        PolygonVertexIndex: *{3 * TRIANGLES_PER_TILE} {{ a: {indices} }}
        GeometryVersion: 124
    }}
    Model: {model}, "Model::Tile_{tile}", "Mesh" {{ Version: 232 }}
''')
        stream.write("}\nConnections: {\n")
        for tile in range(tiles):
            geometry, model = 2 * tile + 1, 2 * tile + 2
            stream.write(f'    C: "OO",{geometry},{model}\n    C: "OO",{model},0\n')
        stream.write("}\n")


def write_collada(path: Path, tiles: int) -> None:
    indices = " ".join(f"{a} {b} {c}" for a, b, c in TRIANGLES)
    with path.open("w", encoding="ascii", newline="\n") as stream:
        stream.write('''<?xml version="1.0" encoding="utf-8"?>
<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
<asset><created>2000-01-01T00:00:00Z</created><modified>2000-01-01T00:00:00Z</modified><unit name="meter" meter="1"/><up_axis>Y_UP</up_axis></asset>
<library_geometries>
''')
        for tile in range(tiles):
            name = f"Tile_{tile}"
            vertices = " ".join(f"{x} {y} {z}" for x, y, z in points(tile))
            stream.write(f'''<geometry id="{name}" name="{name}"><mesh>
<source id="{name}-position"><float_array id="{name}-data" count="{3 * VERTICES_PER_TILE}">{vertices}</float_array>
<technique_common><accessor source="#{name}-data" count="{VERTICES_PER_TILE}" stride="3"><param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/></accessor></technique_common></source>
<vertices id="{name}-vertices"><input semantic="POSITION" source="#{name}-position"/></vertices>
<triangles count="{TRIANGLES_PER_TILE}"><input semantic="VERTEX" offset="0" source="#{name}-vertices"/><p>{indices}</p></triangles>
</mesh></geometry>
''')
        stream.write('</library_geometries>\n<library_visual_scenes><visual_scene id="World">\n')
        for tile in range(tiles):
            stream.write(f'<node id="Node_{tile}" name="Tile_{tile}"><instance_geometry url="#Tile_{tile}"/></node>\n')
        stream.write('''</visual_scene></library_visual_scenes>
<scene><instance_visual_scene url="#World"/></scene></COLLADA>
''')


def write_usda(path: Path, tiles: int) -> None:
    counts = ",".join(["3"] * TRIANGLES_PER_TILE)
    indices = ",".join(f"{a},{b},{c}" for a, b, c in TRIANGLES)
    with path.open("w", encoding="ascii", newline="\n") as stream:
        stream.write('#usda 1.0\n(defaultPrim = "World"\n metersPerUnit = 1\n upAxis = "Y")\ndef Xform "World" {\n')
        for tile in range(tiles):
            vertices = ",".join(f"({x},{y},{z})" for x, y, z in points(tile))
            stream.write(f'''    def Mesh "Tile_{tile}" {{
        uniform token subdivisionScheme = "none"
        point3f[] points = [{vertices}]
        int[] faceVertexCounts = [{counts}]
        int[] faceVertexIndices = [{indices}]
    }}
''')
        stream.write("}\n")


def write_obj(path: Path, tiles: int) -> None:
    with path.open("w", encoding="ascii", newline="\n") as stream:
        for tile in range(tiles):
            stream.write(f"o Tile_{tile}\ns 1\n")
            stream.writelines(f"v {x} {y} {z}\n" for x, y, z in points(tile))
            base = tile * VERTICES_PER_TILE + 1
            stream.writelines(f"f {base + a} {base + b} {base + c}\n" for a, b, c in TRIANGLES)


def write_ply(path: Path, tiles: int) -> None:
    with path.open("wb") as stream:
        stream.write(f'''ply
format binary_little_endian 1.0
element vertex {tiles * VERTICES_PER_TILE}
property float x
property float y
property float z
element face {tiles * TRIANGLES_PER_TILE}
property list uchar uint vertex_indices
end_header
'''.encode("ascii"))
        for tile in range(tiles):
            stream.write(b"".join(XYZ.pack(*position) for position in points(tile)))
        for tile in range(tiles):
            base = tile * VERTICES_PER_TILE
            stream.write(b"".join(
                PLY_TRIANGLE.pack(3, base + a, base + b, base + c) for a, b, c in TRIANGLES
            ))


def write_stl(path: Path, tiles: int) -> None:
    vertices = points(0)
    normals = []
    for a, b, c in TRIANGLES:
        ux, uy, uz = (right - left for left, right in zip(vertices[a], vertices[b]))
        vx, vy, vz = (right - left for left, right in zip(vertices[a], vertices[c]))
        normal = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx)
        length = sqrt(sum(component**2 for component in normal))
        normals.append(tuple(component / length for component in normal))
    with path.open("wb") as stream:
        stream.write(b"Baozi tiled grid".ljust(80, b"\0"))
        stream.write(pack("<I", tiles * TRIANGLES_PER_TILE))
        for tile in range(tiles):
            vertices = points(tile)
            stream.write(b"".join(
                STL_FACET.pack(*normal, *vertices[a], *vertices[b], *vertices[c], 0)
                for normal, (a, b, c) in zip(normals, TRIANGLES)
            ))


WRITERS = {
    "glb": write_glb, "fbx": write_fbx, "dae": write_collada, "usda": write_usda,
    "obj": write_obj, "ply": write_ply, "stl": write_stl,
}


def generate(directory: Path, triangles: int, formats=WRITERS) -> dict[str, Path]:
    directory.mkdir(parents=True, exist_ok=True)
    if triangles <= 0 or triangles % TRIANGLES_PER_TILE:
        raise ValueError(f"triangle count must be a positive multiple of {TRIANGLES_PER_TILE}")
    paths = {}
    for extension in formats:
        path = directory / f"grid-{triangles}.{extension}"
        WRITERS[extension](path, triangles // TRIANGLES_PER_TILE)
        paths[extension] = path
    return paths


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--triangles", type=int, nargs="+", default=SCALES)
    parser.add_argument("--formats", nargs="+", choices=WRITERS, default=tuple(WRITERS))
    args = parser.parse_args()
    for triangles in args.triangles:
        generate(args.directory, triangles, args.formats)


if __name__ == "__main__":
    main()

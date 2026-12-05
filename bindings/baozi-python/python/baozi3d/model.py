"""Immutable algebraic modeling expressions backed by the canonical Recipe v1 compiler.

All lengths are in meters, rotations in degrees, and the up axis is +Y. Geometry
is evaluated only by the native compiler. External asset references are resolved
exclusively from the scenes supplied to compile().
"""
from __future__ import annotations

import builtins
import hashlib
import json
import math
from dataclasses import dataclass, field, fields, replace
from types import MappingProxyType
from typing import Literal, Mapping, Sequence, Union, cast

from . import _baozi3d as _native
from ._baozi3d import (
    BaoziModelError as BaoziModelError,
    CancellationToken,
    CompiledModel as CompiledModel,
    ModelDiagnostic as ModelDiagnostic,
    Profile2D as Profile2D,
    Scene,
)
from ._typing import ModelBudget as ModelBudget

__all__ = [
    "Path3D", "LoftSection", "EdgeSelector", "DeformKind", "Param", "ParamDecl", "ParamRef", "ParamExpr",
    "min_", "max_", "abs_", "clamp", "floor", "ceil", "round",
    "Assembly", "BaoziModelError", "CompiledModel", "FaceSelector", "Material",
    "ModelBudget", "ModelDiagnostic", "Profile2D", "Socket", "Solid",
]

_ZERO = (0.0, 0.0, 0.0)
_ONE = (1.0, 1.0, 1.0)
_UP = (0.0, 1.0, 0.0)
_FORWARD = (0.0, 0.0, 1.0)


class _Symbol:
    """Arithmetic builds source for the native checked expression evaluator."""

    def __add__(self, other: _Number) -> ParamExpr:
        return _binary(self, "+", other)

    def __radd__(self, other: _Number) -> ParamExpr:
        return _binary(other, "+", self)

    def __sub__(self, other: _Number) -> ParamExpr:
        return _binary(self, "-", other)

    def __rsub__(self, other: _Number) -> ParamExpr:
        return _binary(other, "-", self)

    def __mul__(self, other: _Number) -> ParamExpr:
        return _binary(self, "*", other)

    def __rmul__(self, other: _Number) -> ParamExpr:
        return _binary(other, "*", self)

    def __truediv__(self, other: _Number) -> ParamExpr:
        return _binary(self, "/", other)

    def __rtruediv__(self, other: _Number) -> ParamExpr:
        return _binary(other, "/", self)

    def __neg__(self) -> ParamExpr:
        return ParamExpr(f"-{_operand(self)}")


@dataclass(frozen=True)
class ParamRef(_Symbol):
    name: str


@dataclass(frozen=True)
class ParamExpr(_Symbol):
    expr: str


_Number = Union[float, _Symbol]
_Count = Union[int, _Symbol]
_Value = Union[float, int, bool, str]
_Params = Mapping[str, _Value]
_Axis = Union[Literal["x"], Literal["y"], Literal["z"]]


def _operand(value: _Number) -> str:
    if isinstance(value, ParamRef):
        if not value.name.isascii() or not value.name.isidentifier():
            raise ValueError("parameter names in expressions must be ASCII identifiers")
        return value.name
    if isinstance(value, ParamExpr):
        return f"({value.expr})"
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise TypeError("expected a numeric expression operand")
    return json.dumps(value, allow_nan=False)


def _binary(left: _Number, op: str, right: _Number) -> ParamExpr:
    return ParamExpr(f"{_operand(left)} {op} {_operand(right)}")


def _call(name: str, *values: _Number) -> ParamExpr:
    return ParamExpr(f"{name}({', '.join(_operand(v) for v in values)})")


def min_(left: _Number, right: _Number) -> ParamExpr:
    return _call("min", left, right)


def max_(left: _Number, right: _Number) -> ParamExpr:
    return _call("max", left, right)


def abs_(value: _Number) -> ParamExpr:
    return _call("abs", value)


def clamp(value: _Number, lo: _Number, hi: _Number) -> ParamExpr:
    return _call("clamp", value, lo, hi)


def floor(value: _Number) -> ParamExpr:
    return _call("floor", value)


def ceil(value: _Number) -> ParamExpr:
    return _call("ceil", value)


def round(value: _Number) -> ParamExpr:
    """Round halfway values away from zero in a recipe expression."""
    return _call("round", value)


@dataclass(frozen=True)
class ParamDecl:
    type: Literal["float", "int", "bool", "string"]
    default: _Value
    min: float | None = None
    max: float | None = None
    description: str | None = None


class Param:
    """Declare defaults in Assembly(params={...}) and reference them with ParamRef(name)."""

    @staticmethod
    def float(default: builtins.float, *, min: builtins.float | None = None, max: builtins.float | None = None,
              description: builtins.str | None = None) -> ParamDecl:
        return ParamDecl("float", default, min, max, description)

    @staticmethod
    def int(default: builtins.int, *, min: builtins.int | None = None, max: builtins.int | None = None,
            description: builtins.str | None = None) -> ParamDecl:
        return ParamDecl("int", default, min, max, description)

    @staticmethod
    def bool(default: builtins.bool, *, description: builtins.str | None = None) -> ParamDecl:
        return ParamDecl("bool", default, description=description)

    @staticmethod
    def str(default: builtins.str, *, description: builtins.str | None = None) -> ParamDecl:
        return ParamDecl("string", default, description=description)


def _wire(value: object) -> object:
    if isinstance(value, ParamRef):
        return {"$param": value.name}
    if isinstance(value, ParamExpr):
        return {"$expr": value.expr}
    if isinstance(value, Profile2D):
        return {"outer": value.outer, "holes": value.holes}
    if isinstance(value, ParamDecl):
        return {f.name: v for f in fields(value) if (v := getattr(value, f.name)) is not None}
    if isinstance(value, (Material, Socket, Path3D)):
        return {f.name: getattr(value, f.name) for f in fields(value)}
    raise TypeError(f"unsupported recipe value {type(value).__name__}")


def _json(value: object, *, sort_keys: bool = False) -> str:
    return json.dumps(value, default=_wire, allow_nan=False, sort_keys=sort_keys)


def _coordinate(value: _Number, *, preserve_zero: bool = False) -> _Number:
    if isinstance(value, _Symbol):
        return value
    number = float(value)
    if not math.isfinite(number):
        raise ValueError("coordinates must be finite")
    return number if preserve_zero else number or 0.0


def _vector(values: Sequence[_Number], length: int = 3, *, preserve_zero: bool = False) -> tuple[_Number, ...]:
    result = tuple(_coordinate(value, preserve_zero=preserve_zero) for value in values)
    if len(result) != length:
        raise ValueError(f"expected {length} coordinates")
    return result


@dataclass(frozen=True)
class Path3D:
    """Sampled path in meters. Curve constructors take literal sampling arguments."""

    points: Sequence[Sequence[_Number]]
    closed: bool | ParamRef = False
    up_hint: Sequence[_Number] | None = None
    twist_deg: _Number = 0.0

    def __post_init__(self) -> None:
        object.__setattr__(self, "points", tuple(_vector(p, preserve_zero=True) for p in self.points))
        if self.up_hint is not None:
            object.__setattr__(self, "up_hint", _vector(self.up_hint))

    @staticmethod
    def polyline(points: Sequence[Sequence[_Number]], closed: bool | ParamRef = False, *,
                 up_hint: Sequence[_Number] | None = None, twist_deg: _Number = 0.0) -> Path3D:
        path = Path3D(points, closed, up_hint, twist_deg)
        if isinstance(closed, bool) and all(isinstance(v, float) for p in path.points for v in p):
            _native._validate_polyline(cast(Sequence[Sequence[float]], path.points), closed)
        return path

    @staticmethod
    def arc(center: Sequence[float], radius: float, normal: Sequence[float], start_dir: Sequence[float],
            angle_deg: float, segments: int) -> Path3D:
        return Path3D(*_native._path_arc(center, radius, normal, start_dir, angle_deg, segments))

    @staticmethod
    def cubic_bezier(p0: Sequence[float], p1: Sequence[float], p2: Sequence[float], p3: Sequence[float],
                     segments: int) -> Path3D:
        return Path3D(*_native._path_cubic_bezier(p0, p1, p2, p3, segments))

    @staticmethod
    def catmull_rom(control_points: Sequence[Sequence[float]], closed: bool, segments_per_span: int) -> Path3D:
        return Path3D(*_native._path_catmull_rom(control_points, closed, segments_per_span))


@dataclass(frozen=True)
class LoftSection:
    profile: Profile2D
    translate: Sequence[_Number] = _ZERO
    rotate_deg: Sequence[_Number] = _ZERO
    scale: Sequence[_Number] = _ONE
    seam_index: _Count | None = None

    def __post_init__(self) -> None:
        for key in ("translate", "rotate_deg", "scale"):
            object.__setattr__(self, key, _vector(getattr(self, key)))

    def _encode(self) -> dict[str, object]:
        return {"profile": self.profile, "seam_index": self.seam_index, "transform": {
            "translate": self.translate, "rotate_deg": self.rotate_deg, "scale": self.scale,
        }}


@dataclass(frozen=True)
class EdgeSelector:
    """Predicate over logical edges shared by adjacent faces."""

    _json: str

    @staticmethod
    def all() -> EdgeSelector:
        return EdgeSelector('"all"')

    @staticmethod
    def dihedral_angle_gt(deg: _Number) -> EdgeSelector:
        return EdgeSelector(_json({"dihedral_angle_gt": deg}))

    @staticmethod
    def convex() -> EdgeSelector:
        return EdgeSelector('"convex"')

    @staticmethod
    def concave() -> EdgeSelector:
        return EdgeSelector('"concave"')

    @staticmethod
    def face_tag(tag: str | ParamRef, match_mode: Literal["any", "both"] = "any") -> EdgeSelector:
        return EdgeSelector(_json({"face_tag": {"tag": tag, "match_mode": match_mode}}))

    @staticmethod
    def and_(*selectors: EdgeSelector) -> EdgeSelector:
        return EdgeSelector(_json({"and": [json.loads(s._json) for s in selectors]}))

    @staticmethod
    def or_(*selectors: EdgeSelector) -> EdgeSelector:
        return EdgeSelector(_json({"or": [json.loads(s._json) for s in selectors]}))

    @staticmethod
    def not_(selector: EdgeSelector) -> EdgeSelector:
        return EdgeSelector(_json({"not": json.loads(selector._json)}))


@dataclass(frozen=True)
class DeformKind:
    _json: str

    @staticmethod
    def bend(axis: _Axis, bend_axis: _Axis, angle_deg: _Number) -> DeformKind:
        return DeformKind(_json({"kind": "bend", "axis": axis, "bend_axis": bend_axis, "angle_deg": angle_deg}))

    @staticmethod
    def twist(axis: _Axis, angle_deg: _Number) -> DeformKind:
        return DeformKind(_json({"kind": "twist", "axis": axis, "angle_deg": angle_deg}))

    @staticmethod
    def taper(axis: _Axis, scale_start: Sequence[_Number], scale_end: Sequence[_Number]) -> DeformKind:
        return DeformKind(_json({"kind": "taper", "axis": axis, "scale_start": _vector(scale_start, 2),
                                 "scale_end": _vector(scale_end, 2)}))


def _assertion(expect_count: _Count | None, expect_non_empty: bool) -> object:
    if expect_count is not None:
        if expect_non_empty:
            raise ValueError("choose either expect_count or expect_non_empty")
        return {"exact_count": expect_count}
    return "non_empty" if expect_non_empty else "none"


@dataclass(frozen=True)
class Material:
    """Linear PBR material factors."""

    base_color: Sequence[_Number] = (0.8, 0.8, 0.8, 1.0)
    metallic: _Number = 0.0
    roughness: _Number = 0.5
    emissive: Sequence[_Number] = _ZERO
    double_sided: bool | ParamRef = False

    def __post_init__(self) -> None:
        object.__setattr__(self, "base_color", _vector(self.base_color, 4))
        object.__setattr__(self, "emissive", _vector(self.emissive))
        object.__setattr__(self, "metallic", _coordinate(self.metallic))
        object.__setattr__(self, "roughness", _coordinate(self.roughness))


@dataclass(frozen=True)
class Socket:
    """A named frame in the source definition's local coordinates."""

    name: str | ParamRef
    origin: Sequence[_Number] = _ZERO
    up: Sequence[_Number] = _UP
    forward: Sequence[_Number] = _FORWARD

    def __post_init__(self) -> None:
        for key in ("origin", "up", "forward"):
            object.__setattr__(self, key, _vector(getattr(self, key)))


@dataclass(frozen=True)
class FaceSelector:
    """A predicate on logical polygon faces."""

    _json: str

    @staticmethod
    def all() -> FaceSelector:
        return FaceSelector('"all"')

    @staticmethod
    def facing(direction: Sequence[_Number], angle_tol_deg: _Number = 15.0) -> FaceSelector:
        return FaceSelector(_json({"facing": {"dir": _vector(direction), "angle_tol_deg": angle_tol_deg}}))

    @staticmethod
    def in_box(min_pt: Sequence[_Number], max_pt: Sequence[_Number]) -> FaceSelector:
        return FaceSelector(_json({"in_box": {"min": _vector(min_pt), "max": _vector(max_pt)}}))

    @staticmethod
    def tag(name: str | ParamRef) -> FaceSelector:
        return FaceSelector(_json({"tag": name}))

    @staticmethod
    def area_gt(min_area: _Number) -> FaceSelector:
        return FaceSelector(_json({"area_gt": min_area}))

    def __and__(self, other: FaceSelector) -> FaceSelector:
        return FaceSelector(_json({"and": [json.loads(self._json), json.loads(other._json)]}))

    def __or__(self, other: FaceSelector) -> FaceSelector:
        return FaceSelector(_json({"or": [json.loads(self._json), json.loads(other._json)]}))

    def __invert__(self) -> FaceSelector:
        return FaceSelector(_json({"not": json.loads(self._json)}))


@dataclass(frozen=True)
class _MaterialRef:
    value: Material
    name: str | None = None


@dataclass(frozen=True)
class _Placement:
    solid: Solid
    name: str | ParamRef | None = None
    translate: tuple[_Number, ...] = _ZERO
    rotate_deg: tuple[_Number, ...] = _ZERO
    scale: tuple[_Number, ...] = _ONE
    ground: bool | ParamRef = False
    material: _MaterialRef | None = None

    def encode(self, recipe: _RecipeEncoder) -> dict[str, object]:
        return {
            "source": recipe.solid(self.solid),
            "name": self.name,
            "transform": {"translate": self.translate, "rotate_deg": self.rotate_deg, "scale": self.scale},
            "ground": self.ground,
            "material": recipe.material(self.material),
        }


# Recipe v1's compact radial array rotates both the centers and item frames.
# Fixed-orientation arrays lower to ordered group placements during serialization.
@dataclass(frozen=True)
class _FixedRadial:
    count: int
    axis: str
    radius: float

    def placements(self, solid: Solid, recipe: _RecipeEncoder) -> list[dict[str, object]]:
        return [
            _Placement(solid, translate=_radial_offset(self.axis, self.radius, math.tau * i / self.count)).encode(recipe)
            for i in range(self.count)
        ]


def _radial_offset(axis: str, radius: float, angle: float) -> tuple[float, float, float]:
    c, s = radius * math.cos(angle), radius * math.sin(angle)
    return {"x": (0.0, c, s), "y": (c, 0.0, -s), "z": (c, s, 0.0)}[axis]


def _socket_ref(name: str) -> dict[str, str]:
    # Explicit named references remain available even for names matching anchors.
    if name.startswith("named:"):
        return {"named": name[6:]}
    anchors = ("center", "bottom_center", "top_center", "min_x", "max_x", "min_y", "max_y", "min_z", "max_z")
    return {"anchor": name} if name in anchors else {"named": name}


@dataclass(frozen=True, eq=False)
class Solid:
    """An immutable, reusable expression in the procedural operation DAG."""

    _json: str
    _sources: tuple[tuple[str, Solid], ...] = ()
    _material: _MaterialRef | None = None
    _sockets: tuple[Socket, ...] = ()
    _radial: _FixedRadial | None = None
    _params: tuple[tuple[str, ParamDecl], ...] = ()

    @staticmethod
    def _op(op: str, **fields: object) -> Solid:
        return Solid(_json({"op": op, **fields}))

    @staticmethod
    def box(size: Sequence[_Number]) -> Solid:
        return Solid._op("box", size=_vector(size))

    @staticmethod
    def chamfered_box(size: Sequence[_Number], chamfer: _Number) -> Solid:
        return Solid._op("chamfered_box", size=_vector(size), chamfer=chamfer)

    @staticmethod
    def cylinder(radius: _Number, height: _Number, segments: _Count = 32, radius_top: _Number | None = None) -> Solid:
        return Solid._op("cylinder", radius_bottom=radius, radius_top=radius if radius_top is None else radius_top,
                         height=height, segments=segments)

    @staticmethod
    def cone(radius: _Number, height: _Number, segments: _Count = 32) -> Solid:
        return Solid._op("cone", radius=radius, height=height, segments=segments)

    @staticmethod
    def sphere(radius: _Number, segments_u: _Count = 24, segments_v: _Count = 16) -> Solid:
        return Solid._op("sphere", radius=radius, segments_u=segments_u, segments_v=segments_v)

    @staticmethod
    def capsule(radius: _Number, cylinder_height: _Number, segments_u: _Count = 24, segments_v: _Count = 12) -> Solid:
        return Solid._op("capsule", radius=radius, cylinder_height=cylinder_height,
                         segments_u=segments_u, segments_v=segments_v)

    @staticmethod
    def torus(major_radius: _Number, minor_radius: _Number, major_segments: _Count = 32, minor_segments: _Count = 16) -> Solid:
        return Solid._op("torus", major_radius=major_radius, minor_radius=minor_radius,
                         major_segments=major_segments, minor_segments=minor_segments)

    @staticmethod
    def extrude(profile: Profile2D, height: _Number, top_chamfer: _Number | None = None,
                bottom_chamfer: _Number | None = None) -> Solid:
        return Solid._op("extrude", profile={"outer": profile.outer, "holes": profile.holes},
                         height=height, top_chamfer=top_chamfer, bottom_chamfer=bottom_chamfer)

    @staticmethod
    def sweep(profile: Profile2D, path: Path3D, *, scale_end: _Number | None = None) -> Solid:
        return Solid._op("sweep", profile=profile, path=path, scale_end=scale_end)

    @staticmethod
    def loft(sections: Sequence[LoftSection], *, closed: bool | ParamRef = False,
             resample_segments: _Count | None = None) -> Solid:
        return Solid._op("loft", sections=[s._encode() for s in sections], closed=closed,
                         resample_segments=resample_segments)

    def shell(self, thickness: _Number, *, direction: Literal["inward", "outward", "centered"] = "inward",
              open_faces: FaceSelector | None = None, expect_count: _Count | None = None,
              expect_non_empty: bool = False) -> Solid:
        return self._derive("shell", thickness=thickness, direction=direction,
                            open_faces=json.loads(open_faces._json) if open_faces else None,
                            assertion=_assertion(expect_count, expect_non_empty))

    def deform(self, deform: DeformKind, *, segments: _Count | None = None) -> Solid:
        return self._derive("deform", deform=json.loads(deform._json), segments=segments)

    def bend(self, axis: _Axis, bend_axis: _Axis, angle_deg: _Number, *, segments: _Count | None = None) -> Solid:
        return self.deform(DeformKind.bend(axis, bend_axis, angle_deg), segments=segments)

    def twist(self, axis: _Axis, angle_deg: _Number, *, segments: _Count | None = None) -> Solid:
        return self.deform(DeformKind.twist(axis, angle_deg), segments=segments)

    def taper(self, axis: _Axis, scale_start: Sequence[_Number], scale_end: Sequence[_Number], *,
              segments: _Count | None = None) -> Solid:
        return self.deform(DeformKind.taper(axis, scale_start, scale_end), segments=segments)

    def bevel_edges(self, selector: EdgeSelector, width: _Number, *, segments: _Count = 1,
                    expect_count: _Count | None = None, expect_non_empty: bool = False) -> Solid:
        return self._derive("bevel_edges", selector=json.loads(selector._json), width=width, segments=segments,
                            assertion=_assertion(expect_count, expect_non_empty))

    @staticmethod
    def revolve(points_rz: Sequence[Sequence[_Number]], segments: _Count = 32) -> Solid:
        return Solid._op("revolve", points_rz=[_vector(point, 2) for point in points_rz], segments=segments)

    @staticmethod
    def external_part(asset_ref: str | ParamRef) -> Solid:
        return Solid._op("external_part", logical_ref=asset_ref)

    @staticmethod
    def external_solid(asset_ref: str | ParamRef, node_filter: str | ParamRef | None = None, material: Material | None = None) -> Solid:
        result = Solid._op("external_solid", logical_ref=asset_ref, node_filter=node_filter)
        return replace(result, _material=_MaterialRef(material) if material is not None else None)

    def _derive(self, op: str, **fields: object) -> Solid:
        return replace(Solid._op(op, **fields), _sources=(("source", self),), _sockets=self._sockets)

    def _boolean(self, other: Solid, operation: str, engine: Literal["auto", "exact", "robust"]) -> Solid:
        # Auto inherits the compile option; exact and robust are local overrides.
        return replace(Solid._op("boolean", operation=operation, engine=None if engine == "auto" else engine),
                       _sources=(("left", self), ("right", other)))

    def union(self, other: Solid, engine: Literal["auto", "exact", "robust"] = "auto") -> Solid:
        return self._boolean(other, "union", engine)

    def difference(self, other: Solid, engine: Literal["auto", "exact", "robust"] = "auto") -> Solid:
        return self._boolean(other, "difference", engine)

    def intersection(self, other: Solid, engine: Literal["auto", "exact", "robust"] = "auto") -> Solid:
        return self._boolean(other, "intersection", engine)

    __or__ = union
    __sub__ = difference
    __and__ = intersection

    def translate(self, x: _Number, y: _Number, z: _Number) -> Solid:
        return self.transform(translate=(x, y, z))

    def rotate(self, rx: _Number, ry: _Number, rz: _Number) -> Solid:
        return self.transform(rotate_deg=(rx, ry, rz))

    def scale(self, sx: _Number, sy: _Number | None = None, sz: _Number | None = None) -> Solid:
        return self.transform(scale=(sx, sx if sy is None else sy, sx if sz is None else sz))

    def transform(self, translate: Sequence[_Number] = _ZERO, rotate_deg: Sequence[_Number] = _ZERO,
                  scale: Sequence[_Number] = _ONE) -> Solid:
        return self._derive("transform", transform={"translate": _vector(translate),
                            "rotate_deg": _vector(rotate_deg), "scale": _vector(scale)})

    def mirror(self, plane: str | ParamRef) -> Solid:
        if isinstance(plane, ParamRef):
            return self._derive("mirror", axis=plane)
        axis = {"x": "x", "y": "y", "z": "z", "yz": "x", "xz": "y", "xy": "z"}.get(plane.lower())
        if axis is None:
            raise ValueError("mirror plane must be x, y, z, yz, xz, or xy")
        return self._derive("mirror", axis=axis)

    def paint(self, material: Material, selector: FaceSelector | None = None, name: str | None = None) -> Solid:
        result = self._derive("paint_material", selector=json.loads((selector or FaceSelector.all())._json))
        return replace(result, _material=_MaterialRef(material, name))

    def tag(self, tag: str | ParamRef, selector: FaceSelector) -> Solid:
        return self._derive("tag_faces", tag=tag, selector=json.loads(selector._json))

    def array_linear(self, count: _Count, step: Sequence[_Number]) -> Solid:
        return replace(self._derive("array_linear", count=count, step=_vector(step)), _sockets=())

    def array_radial(self, count: _Count, axis: str = "y", radius: _Number = 0.0, rotate_items: bool = True) -> Solid:
        axis = axis.lower()
        axes = {"x": (1, 0, 0), "y": (0, 1, 0), "z": (0, 0, 1)}
        if axis not in axes:
            raise ValueError("radial axis must be x, y, or z")
        if not rotate_items:
            if isinstance(count, _Symbol) or isinstance(radius, _Symbol):
                raise TypeError("fixed-orientation radial arrays require a literal count and radius")
            return replace(Solid._op("group"), _sources=(("source", self),), _radial=_FixedRadial(count, axis, radius))
        offset = (0, radius, 0) if axis == "x" else (radius, 0, 0)
        source = self.translate(*offset) if radius else self
        return replace(source._derive("array_radial", count=count, axis=axes[axis], angle_deg=360.0), _sockets=())

    def with_socket(self, name: str | ParamRef, origin: Sequence[_Number], up: Sequence[_Number] = _UP,
                    forward: Sequence[_Number] = _FORWARD) -> Solid:
        sockets = self._sockets + (Socket(name, origin, up, forward),)
        # DefineSockets replaces the socket table in the kernel. Retain all authored frames.
        source = self._sources[0][1] if json.loads(self._json)["op"] == "define_sockets" else self
        result = source._derive("define_sockets", sockets=sockets)
        return replace(result, _sockets=sockets, _params=self._params)

    def place_on_top(self, top: Solid, offset: Sequence[_Number] = _ZERO) -> Solid:
        """Assemble using the bounds anchors and an additional vertical gap."""
        x, y, z = _vector(offset)
        if x or z:
            raise ValueError("Recipe v1 place_on_top supports only a vertical offset")
        return replace(Solid._op("place_on_top", gap=y), _sources=(("target", self), ("child", top)))

    def attach(self, base_socket: str, child: Solid, child_socket: str) -> Solid:
        """Align named sockets or built-in anchors such as 'top_center'."""
        return replace(Solid._op("attach_socket", target_socket=_socket_ref(base_socket),
                                 child_socket=_socket_ref(child_socket)),
                       _sources=(("target", self), ("child", child)))

    def with_params(self, **declarations: ParamDecl) -> Solid:
        """Declare recipe parameters on this solid and any assembly that uses it."""
        return replace(self, _params=self._params + tuple(declarations.items()))

    def to_template_json(self, name: str | None = None) -> str:
        return Assembly(name).add(self).to_template_json()

    def to_recipe_json(self, name: str | None = None, *, params: _Params | None = None) -> str:
        return Assembly(name).add(self).to_recipe_json(params=params)

    def digest(self, name: str | None = None, *, params: _Params | None = None) -> str:
        return Assembly(name).add(self).digest(params=params)

    def compile(
        self, *, name: str | None = None, params: _Params | None = None, budget: ModelBudget | None = None,
        engine: Literal["auto", "exact", "robust"] = "auto", validate_f32_precision: bool = False,
        smooth_angle_deg: float = 45.0, check_coarse_overlap: bool = False,
        assets: dict[str, Scene] | None = None,
        cancellation: CancellationToken | None = None,
    ) -> CompiledModel:
        return Assembly(name).add(self).compile(
            params=params, budget=budget, engine=engine, validate_f32_precision=validate_f32_precision,
            smooth_angle_deg=smooth_angle_deg, check_coarse_overlap=check_coarse_overlap,
            assets=assets, cancellation=cancellation,
        )


@dataclass(frozen=True)
class Assembly:
    """Ordered scene placements and animation tracks with shared definitions."""

    name: str | ParamRef | None = None
    _roots: tuple[_Placement, ...] = field(default=(), repr=False)
    _animations: tuple[str, ...] = field(default=(), repr=False)

    params: Mapping[str, ParamDecl] = field(default_factory=dict, hash=False)

    def __post_init__(self) -> None:
        object.__setattr__(self, "params", MappingProxyType(dict(self.params)))

    def add(self, solid: Solid, *, name: str | ParamRef | None = None, translate: Sequence[_Number] = _ZERO,
            rotate_deg: Sequence[_Number] = _ZERO, scale: Sequence[_Number] = _ONE, ground: bool | ParamRef = False,
            material: Material | None = None) -> Assembly:
        placement = _Placement(solid, name, _vector(translate), _vector(rotate_deg), _vector(scale), ground,
                               _MaterialRef(material) if material is not None else None)
        return replace(self, _roots=self._roots + (placement,))

    def add_animation(self, target_node: str | ParamRef, name: str | ParamRef, channel: Literal["translation", "rotation", "scale"],
                      keyframes: Sequence[tuple[_Number, Sequence[_Number]]]) -> Assembly:
        """Add a named clip track. Rotation samples are XYZW quaternions."""
        timestamps = [time for time, _ in keyframes]
        values = [_vector(value, 4 if channel == "rotation" else 3) for _, value in keyframes]
        track = _json({"clip": name, "target": target_node, "timestamps": timestamps, "values": {channel: values},
                            "interpolation": "slerp" if channel == "rotation" else "linear"})
        return replace(self, _animations=self._animations + (track,))

    def _recipe_json(self, budget: ModelBudget | None = None, *, template: bool = False) -> str:
        encoder = _RecipeEncoder(budget, len(self._roots), self.params)
        roots = [placement.encode(encoder) for placement in self._roots]
        encoded = _json({
            "schema_version": 1,
            **({"params": encoder.params} if template or encoder.params else {}),
            "name": self.name,
            "defs": encoder.defs,
            "materials": encoder.materials,
            "roots": roots,
            "animations": [json.loads(track) for track in self._animations],
        })
        # ASCII JSON has one UTF-8 byte per character, including escaped names.
        encoder.check_budget(recipe_bytes=len(encoded))
        return encoded

    def to_template_json(self) -> str:
        return self._recipe_json(template=True)

    def to_recipe_json(self, *, params: _Params | None = None) -> str:
        return _native.canonicalize_recipe_json(self._recipe_json(), params=params)[0]

    def digest(self, *, params: _Params | None = None) -> str:
        return _native.canonicalize_recipe_json(self._recipe_json(), params=params)[1]

    def compile(
        self, *, params: _Params | None = None, budget: ModelBudget | None = None, engine: Literal["auto", "exact", "robust"] = "auto",
        validate_f32_precision: bool = False, smooth_angle_deg: float = 45.0,
        check_coarse_overlap: bool = False, assets: dict[str, Scene] | None = None,
        cancellation: CancellationToken | None = None,
    ) -> CompiledModel:
        if cancellation is not None and cancellation.is_cancelled:
            # Native code constructs the structured cancellation error before parsing.
            return _native.compile_recipe_json("", cancellation=cancellation)
        return _native.compile_recipe_json(
            self._recipe_json(budget), params=params, budget=budget, engine=engine,
            validate_f32_precision=validate_f32_precision, smooth_angle_deg=smooth_angle_deg,
            check_coarse_overlap=check_coarse_overlap, assets=assets, cancellation=cancellation,
        )


class _RecipeEncoder:
    """Deterministic postorder names and structural sharing for each serialization."""

    def __init__(self, budget: ModelBudget | None, roots: int, params: Mapping[str, ParamDecl]) -> None:
        self.params = dict(params)
        self.budget = budget
        self._placements = roots
        self.defs: dict[str, dict[str, object]] = {}
        self.materials: dict[str, Material] = {}
        self._seen: dict[Solid, str] = {}
        self._definitions: dict[str, str] = {}
        self._radials: dict[tuple[str, _FixedRadial], str] = {}
        self.check_budget()

    def check_budget(self, *, new_defs: int = 0, new_placements: int = 0, recipe_bytes: int = 0) -> None:
        placements = self._placements + new_placements
        _native._check_model_encoding(
            len(self.defs) + new_defs + placements, placements, recipe_bytes, budget=self.budget,
        )

    def material(self, ref: _MaterialRef | None) -> str | None:
        if ref is None:
            return None
        if ref.name is not None:
            name = ref.name
        else:
            for name, existing in self.materials.items():
                if existing == ref.value:
                    return name
            # Use a content-derived name to avoid collisions with traversal-order IDs.
            name = "material_" + hashlib.sha256(_json(ref.value, sort_keys=True).encode()).hexdigest()
        if name in self.materials and self.materials[name] != ref.value:
            raise ValueError(f"conflicting material definition {name!r}")
        self.materials[name] = ref.value
        return name

    def solid(self, solid: Solid) -> str:
        # An explicit stack avoids Python's recursion limit on long expression chains.
        stack = [(solid, False)]
        while stack:
            node, ready = stack.pop()
            if node in self._seen:
                continue
            if not ready:
                stack.append((node, True))
                stack.extend((source, False) for _, source in reversed(node._sources))
                continue
            for name, declaration in node._params:
                if self.params.setdefault(name, declaration) != declaration:
                    raise ValueError(f"conflicting parameter declaration {name!r}")
            fields: dict[str, object] = json.loads(node._json)
            radial = node._radial
            if radial is not None:
                source = node._sources[0][1]
                radial_key = (self._seen[source], radial)
                if radial_key in self._radials:
                    self._seen[node] = self._radials[radial_key]
                    continue
                if radial.count < 0:
                    raise OverflowError("radial array count must be nonnegative")
                self.check_budget(new_defs=1, new_placements=radial.count)
                fields["children"] = radial.placements(source, self)
            else:
                fields.update((key, self._seen[source]) for key, source in node._sources)
            if node._material is not None:
                fields["material"] = self.material(node._material)
            key = _json(fields, sort_keys=True)
            if key not in self._definitions:
                if radial is None:
                    self.check_budget(new_defs=1)
                else:
                    self._placements += radial.count
                name = f"def_{len(self.defs)}"
                self.defs[name] = fields
                self._definitions[key] = name
            self._seen[node] = self._definitions[key]
            if radial is not None:
                self._radials[radial_key] = self._seen[node]
        return self._seen[solid]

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
import struct
from collections import abc
from dataclasses import dataclass, field, fields, replace
from itertools import islice
from types import MappingProxyType
from typing import Literal, Union, cast

from . import _baozi3d as _native
from ._baozi3d import (
    BaoziModelError as BaoziModelError,
    CancellationToken,
    CompiledModel as CompiledModel,
    ModelDiagnostic as ModelDiagnostic,
    Profile2D as Profile2D,
    Scene,
    check_recipe_bzi as check_recipe_bzi,
    compile_recipe_text as compile_recipe_text,
    format_recipe_bzi as format_recipe_bzi,
    format_source_bzi as format_source_bzi,
    parse_bzi_to_recipe_json as parse_bzi_to_recipe_json,
)
from ._typing import (
    ModelBudget as ModelBudget,
    NormalWeighting as NormalWeighting,
    ParamKind as ParamKind,
    ParamValue as _Value,
    PreviewMode as PreviewMode,
    TemplateBudget as TemplateBudget,
    TextByteSpan as TextByteSpan,
    TextCheckReport as TextCheckReport,
    TextCheckStats as TextCheckStats,
    TextCheckUsage as TextCheckUsage,
    TextDiagnostic as TextDiagnostic,
    TextParseBudget as TextParseBudget,
)

__all__ = [
    "Path3D", "PathSpec", "LoftSection", "EdgeSelector", "DeformKind", "Param", "ParamDecl", "ParamKind", "ParamRef", "ParamExpr",
    "min_", "max_", "abs_", "clamp", "floor", "ceil", "round",
    "Assembly", "BaoziModelError", "CompiledModel", "FaceSelector", "Material",
    "ModelBudget", "ModelDiagnostic", "Profile2D", "Socket", "SocketRef", "Solid",
    "AlignAnchor", "AlphaMode", "Attach", "AxisAlign", "CavityAoSpec", "CreaseRule", "DecalPattern",
    "DecalProjection", "EdgeWearSpec", "Joint", "Motion", "RoughnessNoiseSpec",
    "NormalWeighting", "PreviewMode", "ScalarPattern", "Skeleton", "SkinBind", "Texture", "TextureSlot",
    "TemplateBudget", "TextByteSpan", "TextCheckReport", "TextCheckStats", "TextCheckUsage",
    "TextDiagnostic", "TextParseBudget",
    "check_recipe_bzi", "compile_recipe_text", "format_recipe_bzi", "format_source_bzi", "parse_bzi_to_recipe_json",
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
_Params = abc.Mapping[str, _Value]
_Axis = Union[Literal["x"], Literal["y"], Literal["z"]]
_Name = Union[str, ParamRef]
_Flag = Union[bool, ParamRef]
_Interpolation = Union[Literal["linear"], Literal["step"], Literal["slerp"]]
_Extrapolation = Union[Literal["clamp"], Literal["repeat"], Literal["ping_pong"]]
_EulerOrder = Union[Literal["xyz"], Literal["xzy"], Literal["yxz"], Literal["yzx"], Literal["zxy"], Literal["zyx"]]
_OscillationChannel = Union[Literal["rotate"], Literal["translate"], Literal["scale"]]
AlignAnchor = Union[Literal["min"], Literal["center"], Literal["max"]]


class _ParameterSnapshot(abc.Mapping[str, _Value]):
    """Record overrides as the native resolver reads them within its limits."""

    def __init__(self, source: _Params) -> None:
        self.source = source
        self.captured: dict[str, _Value] = {}

    def __getitem__(self, key: str) -> _Value:
        value = self.source[key]
        self.captured[key] = value
        return value

    def __iter__(self) -> abc.Iterator[str]:
        return iter(self.source)

    def __len__(self) -> int:
        return len(self.source)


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
    type: ParamKind
    default: _Value
    min: float | int | None = None
    max: float | int | None = None
    description: str | None = None

    def __post_init__(self) -> None:
        value_types = {"float": (int, float), "int": (int,), "uint": (int,), "bool": (bool,), "string": (str,)}
        expected = value_types.get(self.type)
        if expected is None:
            raise TypeError(f"unknown parameter type {self.type!r}")
        numeric = self.type in ("float", "int", "uint")
        for name, value in (("default", self.default), ("min", self.min), ("max", self.max)):
            if name != "default":
                if value is None:
                    continue
                if not numeric:
                    raise TypeError("only numeric parameters may have bounds")
            if not isinstance(value, expected) or (numeric and isinstance(value, bool)):
                raise TypeError(f"expected {self.type} parameter {name}")
            if self.type == "uint" and isinstance(value, int) and not 0 <= value <= 2**64 - 1:
                raise ValueError(f"uint parameter {name} must fit in an unsigned 64-bit integer")

    def _identity(self) -> tuple[object, ...]:
        values = tuple((type(value) is bool, value) for value in (self.default, self.min, self.max))
        return self.type, values, self.description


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
    def uint(default: builtins.int, *, min: builtins.int | None = None, max: builtins.int | None = None,
             description: builtins.str | None = None) -> ParamDecl:
        """Declare an unsigned 64-bit integer, such as a procedural texture seed."""
        return ParamDecl("uint", default, min, max, description)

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
    if isinstance(value, (Material, TextureSlot, AlphaMode, CreaseRule, Joint, Skeleton)):
        return value._encode()
    if isinstance(value, (Attach, DecalPattern, DecalProjection, Motion, PathSpec, ScalarPattern, SkinBind, Texture)):
        return json.loads(value._json)
    if isinstance(value, (CavityAoSpec, EdgeWearSpec, Path3D, RoughnessNoiseSpec, Socket)):
        return {f.name: getattr(value, f.name) for f in fields(value)}
    raise TypeError(f"unsupported recipe value {type(value).__name__}")


def _json(value: object, *, sort_keys: bool = False) -> str:
    return json.dumps(value, default=_wire, allow_nan=False, sort_keys=sort_keys)


def _normalize_definition_numbers(value: object) -> object:
    if isinstance(value, float) and value.is_integer():
        return int(value)
    if isinstance(value, dict):
        return {key: _normalize_definition_numbers(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [_normalize_definition_numbers(item) for item in value]
    return value


def _coordinate(value: _Number, *, preserve_zero: bool = False) -> _Number:
    if isinstance(value, _Symbol):
        return value
    if isinstance(value, bool):
        raise TypeError("coordinates must be numeric, got bool")
    number = float(value)
    if not math.isfinite(number):
        raise ValueError("coordinates must be finite")
    return number if preserve_zero else number or 0.0


def _vector(values: abc.Sequence[_Number], length: int = 3, *, preserve_zero: bool = False) -> tuple[_Number, ...]:
    result = tuple(_coordinate(value, preserve_zero=preserve_zero) for value in islice(values, length + 1))
    if len(result) != length:
        raise ValueError(f"expected {length} coordinates")
    return result


_MAX_DECLARATIVE_CONTROL_POINTS = 65_536


def _path_vectors(points: abc.Iterable[abc.Sequence[_Number]], closed: _Flag, *,
                  preserve_zero: bool = False,
                  limit: int | None = None) -> abc.Iterator[tuple[_Number, ...]]:
    # Symbolic paths need a bounded snapshot before literal validation can run.
    cap = _native._MAX_PATH_SEGMENTS + int(closed is not True) if limit is None else limit
    for index, point in enumerate(points):
        if index >= cap:
            error = _native.BaoziLimitExceededError("path exceeds the segment budget")
            error.code = "model.budget_exceeded"
            raise error
        yield _vector(point, preserve_zero=preserve_zero)


@dataclass(frozen=True)
class Path3D:
    """Sampled path in meters. Curve constructors take literal sampling arguments."""

    points: abc.Sequence[abc.Sequence[_Number]]
    closed: bool | ParamRef = False
    up_hint: abc.Sequence[_Number] | None = None
    twist_deg: _Number = 0.0

    def __init__(self, points: abc.Iterable[abc.Sequence[_Number]], closed: _Flag = False,
                 up_hint: abc.Sequence[_Number] | None = None, twist_deg: _Number = 0.0) -> None:
        snapshot = tuple(_path_vectors(points, closed, preserve_zero=True))
        if isinstance(closed, bool) and all(isinstance(v, float) for p in snapshot for v in p):
            _native._validate_polyline(cast(abc.Sequence[abc.Sequence[float]], snapshot), closed)
        object.__setattr__(self, "points", snapshot)
        object.__setattr__(self, "closed", closed)
        object.__setattr__(self, "up_hint", None if up_hint is None else _vector(up_hint))
        object.__setattr__(self, "twist_deg", twist_deg)

    @staticmethod
    def _from_native(points: abc.Sequence[abc.Sequence[float]], closed: bool) -> Path3D:
        path = object.__new__(Path3D)
        object.__setattr__(path, "points", tuple(tuple(point) for point in points))
        object.__setattr__(path, "closed", closed)
        object.__setattr__(path, "up_hint", None)
        object.__setattr__(path, "twist_deg", 0.0)
        return path

    @staticmethod
    def polyline(points: abc.Iterable[abc.Sequence[_Number]], closed: bool | ParamRef = False, *,
                 up_hint: abc.Sequence[_Number] | None = None, twist_deg: _Number = 0.0) -> Path3D:
        return Path3D(points, closed, up_hint, twist_deg)

    @staticmethod
    def arc(center: abc.Sequence[float], radius: float, normal: abc.Sequence[float], start_dir: abc.Sequence[float],
            angle_deg: float, segments: int) -> Path3D:
        return Path3D._from_native(*_native._path_arc(center, radius, normal, start_dir, angle_deg, segments))

    @staticmethod
    def cubic_bezier(p0: abc.Sequence[float], p1: abc.Sequence[float], p2: abc.Sequence[float], p3: abc.Sequence[float],
                     segments: int) -> Path3D:
        return Path3D._from_native(*_native._path_cubic_bezier(p0, p1, p2, p3, segments))

    @staticmethod
    def catmull_rom(control_points: abc.Iterable[abc.Sequence[float]], closed: bool, segments_per_span: int) -> Path3D:
        return Path3D._from_native(*_native._path_catmull_rom(control_points, closed, segments_per_span))


@dataclass(frozen=True)
class PathSpec:
    """Declarative sweep curve sampled under the model budget after parameters resolve."""

    _json: str

    @staticmethod
    def _curve(kind: str, up_hint: abc.Sequence[_Number] | None, twist_deg: _Number, **values: object) -> PathSpec:
        return PathSpec(_json({"kind": kind, **values, "up_hint": _vector(up_hint) if up_hint is not None else None,
                               "twist_deg": twist_deg}))

    @staticmethod
    def arc(center: abc.Sequence[_Number], radius: _Number, normal: abc.Sequence[_Number],
            start_dir: abc.Sequence[_Number], angle_deg: _Number, segments: _Count, *,
            up_hint: abc.Sequence[_Number] | None = None, twist_deg: _Number = 0.0) -> PathSpec:
        """Describe a signed circular arc. Exactly one revolution closes the path."""
        return PathSpec._curve("arc", up_hint, twist_deg, center=_vector(center), radius=radius,
                               normal=_vector(normal), start_dir=_vector(start_dir), angle_deg=angle_deg,
                               segments=segments)

    @staticmethod
    def cubic_bezier(p0: abc.Sequence[_Number], p1: abc.Sequence[_Number], p2: abc.Sequence[_Number],
                     p3: abc.Sequence[_Number], segments: _Count, *,
                     up_hint: abc.Sequence[_Number] | None = None, twist_deg: _Number = 0.0) -> PathSpec:
        return PathSpec._curve("cubic_bezier", up_hint, twist_deg, p0=_vector(p0), p1=_vector(p1),
                               p2=_vector(p2), p3=_vector(p3), segments=segments)

    @staticmethod
    def catmull_rom(control_points: abc.Iterable[abc.Sequence[_Number]], closed: _Flag, segments_per_span: _Count, *,
                    up_hint: abc.Sequence[_Number] | None = None, twist_deg: _Number = 0.0) -> PathSpec:
        return PathSpec._curve(
            "catmull_rom",
            up_hint,
            twist_deg,
            control_points=list(_path_vectors(control_points, closed, limit=_MAX_DECLARATIVE_CONTROL_POINTS)),
            closed=closed,
            segments_per_span=segments_per_span,
        )


@dataclass(frozen=True)
class LoftSection:
    profile: Profile2D
    translate: abc.Sequence[_Number] = _ZERO
    rotate_deg: abc.Sequence[_Number] = _ZERO
    scale: abc.Sequence[_Number] = _ONE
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
    def boolean_seam() -> EdgeSelector:
        """Match edges introduced by a Boolean operation."""
        return EdgeSelector('"boolean_seam"')

    @staticmethod
    def on_seam(a: _Name, b: _Name) -> EdgeSelector:
        """Match a Boolean seam between two named origins, or within one if they are equal."""
        return EdgeSelector(_json({"on_seam": {"a": a, "b": b}}))

    @staticmethod
    def sharp() -> EdgeSelector:
        """Match edges whose unsigned dihedral angle is at least 30 degrees."""
        return EdgeSelector('"sharp"')

    @staticmethod
    def vertical() -> EdgeSelector:
        """Match edges within 15 degrees of the Y axis."""
        return EdgeSelector('"vertical"')

    @staticmethod
    def horizontal() -> EdgeSelector:
        """Match edges within 15 degrees of the XZ plane."""
        return EdgeSelector('"horizontal"')

    @staticmethod
    def top_rim() -> EdgeSelector:
        """Match edges with exactly one incident boundary normal within 15 degrees of +Y."""
        return EdgeSelector('"top_rim"')

    @staticmethod
    def bottom_rim() -> EdgeSelector:
        """Match edges with exactly one incident boundary normal within 15 degrees of -Y."""
        return EdgeSelector('"bottom_rim"')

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
    def taper(axis: _Axis, scale_start: abc.Sequence[_Number], scale_end: abc.Sequence[_Number]) -> DeformKind:
        return DeformKind(_json({"kind": "taper", "axis": axis, "scale_start": _vector(scale_start, 2),
                                 "scale_end": _vector(scale_end, 2)}))


def _assertion(expect_count: _Count | None, expect_non_empty: bool) -> object:
    if expect_count is not None:
        if expect_non_empty:
            raise ValueError("choose either expect_count or expect_non_empty")
        return {"exact_count": expect_count}
    return "non_empty" if expect_non_empty else "none"


@dataclass(frozen=True)
class CreaseRule:
    """Weight edges matching a selector. An integer assertion is an exact edge count."""

    selector: EdgeSelector
    weight: _Number
    assertion: Literal["none", "non_empty"] | _Count = "none"

    def _encode(self) -> dict[str, object]:
        return {
            "selector": json.loads(self.selector._json),
            "weight": self.weight,
            "assertion": self.assertion if isinstance(self.assertion, str) else _assertion(self.assertion, False),
        }


@dataclass(frozen=True)
class ScalarPattern:
    """Periodic height field for a procedural tangent-space normal map."""

    _json: str

    @staticmethod
    def sine(cycles: tuple[_Count, _Count]) -> ScalarPattern:
        return ScalarPattern(_json({"kind": "sine", "cycles": cycles}))

    @staticmethod
    def brushed_metal(streaks: _Count, seed: _Count = 0) -> ScalarPattern:
        return ScalarPattern(_json({"kind": "brushed_metal", "streaks": streaks, "seed": seed}))

    @staticmethod
    def perlin_fbm(scale: _Count, octaves: _Count, persistence_bp: _Count, seed: _Count = 0) -> ScalarPattern:
        """Periodic Perlin fBm with octave persistence in thousandths."""
        return ScalarPattern(_json({"kind": "perlin_fbm", "scale": scale, "octaves": octaves,
                                    "persistence_bp": persistence_bp, "seed": seed}))

    @staticmethod
    def worley(cells: _Count, jitter_bp: _Count, seed: _Count = 0) -> ScalarPattern:
        """Periodic distance to the nearest cell feature, with jitter in thousandths."""
        return ScalarPattern(_json({"kind": "worley", "cells": cells, "jitter_bp": jitter_bp, "seed": seed}))

    @staticmethod
    def diamond_knurl(cells_u: _Count, cells_v: _Count, depth_bp: _Count) -> ScalarPattern:
        """Raise periodic diamond peaks to a height specified in thousandths."""
        return ScalarPattern(_json({"kind": "diamond_knurl", "cells_u": cells_u, "cells_v": cells_v,
                                    "depth_bp": depth_bp}))


@dataclass(frozen=True)
class Texture:
    """A procedural image. Color patterns take linear RGBA, with data maps packed separately."""

    _json: str

    @staticmethod
    def _pattern(kind: str, width: _Count, height: _Count, **values: object) -> Texture:
        return Texture(_json({"kind": kind, "width": width, "height": height, **values}))

    @staticmethod
    def checker(width: _Count, height: _Count, color_a: abc.Sequence[_Number], color_b: abc.Sequence[_Number],
                tiles: tuple[_Count, _Count]) -> Texture:
        return Texture._pattern("checker", width, height, color_a=_vector(color_a, 4),
                                color_b=_vector(color_b, 4), tiles=tiles)

    @staticmethod
    def stripes(width: _Count, height: _Count, color_a: abc.Sequence[_Number], color_b: abc.Sequence[_Number],
                count: _Count, *, axis: Literal["u", "v"] | ParamRef = "u") -> Texture:
        return Texture._pattern("stripes", width, height, color_a=_vector(color_a, 4),
                                color_b=_vector(color_b, 4), count=count, axis=axis)

    @staticmethod
    def grid(width: _Count, height: _Count, color_a: abc.Sequence[_Number], color_b: abc.Sequence[_Number],
             tiles: tuple[_Count, _Count], line_width: _Number) -> Texture:
        return Texture._pattern("grid", width, height, color_a=_vector(color_a, 4),
                                color_b=_vector(color_b, 4), tiles=tiles, line_width=line_width)

    @staticmethod
    def gradient(width: _Count, height: _Count, color_a: abc.Sequence[_Number], color_b: abc.Sequence[_Number],
                 *, axis: Literal["u", "v"] | ParamRef = "u") -> Texture:
        return Texture._pattern("gradient", width, height, color_a=_vector(color_a, 4),
                                color_b=_vector(color_b, 4), axis=axis)

    @staticmethod
    def brushed_metal(width: _Count, height: _Count, color_a: abc.Sequence[_Number], color_b: abc.Sequence[_Number],
                      streaks: _Count, seed: _Count = 0) -> Texture:
        return Texture._pattern("brushed_metal", width, height, color_a=_vector(color_a, 4),
                                color_b=_vector(color_b, 4), streaks=streaks, seed=seed)

    @staticmethod
    def brick(width: _Count, height: _Count, brick_color: abc.Sequence[_Number], mortar_color: abc.Sequence[_Number],
              tiles: tuple[_Count, _Count], mortar_width: _Number) -> Texture:
        return Texture._pattern("brick", width, height, brick_color=_vector(brick_color, 4),
                                mortar_color=_vector(mortar_color, 4), tiles=tiles, mortar_width=mortar_width)

    @staticmethod
    def perlin_fbm(width: _Count, height: _Count, color_a: abc.Sequence[_Number], color_b: abc.Sequence[_Number],
                   scale: _Count, octaves: _Count, persistence_bp: _Count, seed: _Count = 0) -> Texture:
        """Blend linear RGBA colors with periodic Perlin fBm."""
        return Texture._pattern("perlin_fbm", width, height, color_a=_vector(color_a, 4), color_b=_vector(color_b, 4),
                                scale=scale, octaves=octaves, persistence_bp=persistence_bp, seed=seed)

    @staticmethod
    def worley_cells(width: _Count, height: _Count, color_a: abc.Sequence[_Number], color_b: abc.Sequence[_Number],
                     cells: _Count, jitter_bp: _Count, seed: _Count = 0) -> Texture:
        """Blend linear RGBA colors with periodic nearest-cell distances."""
        return Texture._pattern("worley_cells", width, height, color_a=_vector(color_a, 4), color_b=_vector(color_b, 4),
                                cells=cells, jitter_bp=jitter_bp, seed=seed)

    @staticmethod
    def metallic_roughness(width: _Count, height: _Count, occlusion: _Number, roughness: _Number,
                           metallic: _Number) -> Texture:
        """Pack occlusion, roughness, and metallic in the red, green, and blue channels."""
        return Texture._pattern("metallic_roughness", width, height, occlusion=occlusion,
                                roughness=roughness, metallic=metallic)

    @staticmethod
    def normal_map(width: _Count, height: _Count, height_source: ScalarPattern, strength: _Number = 1.0) -> Texture:
        return Texture._pattern("normal_map", width, height, height_source=height_source, strength=strength)


def _unchanged(value: _Number) -> _Number:
    return value


@dataclass(frozen=True)
class _MaterialValues:
    number: abc.Callable[[_Number], _Number] = _unchanged
    params: _Params | None = None

    def reference(self, value: _Name | _Flag) -> _Value | ParamRef:
        if isinstance(value, ParamRef) and self.params is not None:
            return self.params[value.name]
        return value

    def count(self, value: _Count) -> _Count:
        if not isinstance(value, _Symbol):
            return value
        resolved = self.number(value)
        return resolved if isinstance(resolved, _Symbol) else int(resolved)

    def f32(self, value: _Number) -> _Number:
        resolved = self.number(value)
        if isinstance(resolved, _Symbol):
            return resolved
        # Use the wire precision for M4 fields, preserving the legacy material hash inputs.
        return cast(float, struct.unpack("<f", struct.pack("<f", resolved))[0]) or 0.0


@dataclass(frozen=True)
class TextureSlot:
    """Reference a named texture and optionally transform its UV coordinates."""

    texture: _Name
    uv_set: _Count = 0
    offset: abc.Sequence[_Number] = (0.0, 0.0)
    rotation_deg: _Number = 0.0
    scale: abc.Sequence[_Number] = (1.0, 1.0)

    def __post_init__(self) -> None:
        object.__setattr__(self, "offset", _vector(self.offset, 2))
        object.__setattr__(self, "rotation_deg", _coordinate(self.rotation_deg))
        object.__setattr__(self, "scale", _vector(self.scale, 2))

    def _encode(self, values: _MaterialValues = _MaterialValues()) -> dict[str, object]:
        slot: dict[str, object] = {"texture": values.reference(self.texture)}
        for key, resolved, default in (
            ("uv_set", values.count(self.uv_set), 0),
            ("offset", tuple(map(values.f32, self.offset)), (0.0, 0.0)),
            ("rotation_deg", values.f32(self.rotation_deg), 0.0),
            ("scale", tuple(map(values.f32, self.scale)), (1.0, 1.0)),
        ):
            if resolved != default:
                slot[key] = resolved
        return slot


_AlphaModeName = Union[Literal["opaque"], Literal["mask"], Literal["blend"]]


@dataclass(frozen=True)
class AlphaMode:
    """Alpha coverage mode. Masking discards fragments below the cutoff."""

    mode: _AlphaModeName
    cutoff: _Number = 0.5

    def __post_init__(self) -> None:
        object.__setattr__(self, "cutoff", _coordinate(self.cutoff))

    @staticmethod
    def mask(cutoff: _Number = 0.5) -> AlphaMode:
        return AlphaMode("mask", cutoff)

    def _encode(self, values: _MaterialValues = _MaterialValues()) -> dict[str, object]:
        encoded: dict[str, object] = {"mode": self.mode}
        if self.mode == "mask" and (cutoff := values.f32(self.cutoff)) != 0.5:
            encoded["cutoff"] = cutoff
        return encoded


_MATERIAL_FACTOR_DEFAULTS = (
    ("emissive_strength", 1.0), ("ior", 1.5), ("transmission", 0.0),
    ("clearcoat", 0.0), ("clearcoat_roughness", 0.0), ("normal_scale", 1.0), ("occlusion_strength", 1.0),
)
_MATERIAL_TEXTURE_FIELDS = (
    "base_color_texture", "metallic_roughness_texture", "normal_texture", "emissive_texture", "occlusion_texture",
)


@dataclass(frozen=True)
class Material:
    """Linear PBR factors and optional named procedural texture bindings."""

    base_color: abc.Sequence[_Number] = (0.8, 0.8, 0.8, 1.0)
    metallic: _Number = 0.0
    roughness: _Number = 0.5
    emissive: abc.Sequence[_Number] = _ZERO
    double_sided: _Flag = False
    emissive_strength: _Number | None = None
    transmission: _Number | None = None
    ior: _Number | None = None
    clearcoat: _Number | None = None
    clearcoat_roughness: _Number | None = None
    alpha_mode: AlphaMode | _AlphaModeName | None = None
    unlit: _Flag | None = None
    base_color_texture: TextureSlot | _Name | None = None
    metallic_roughness_texture: TextureSlot | _Name | None = None
    normal_texture: TextureSlot | _Name | None = None
    normal_scale: _Number | None = None
    emissive_texture: TextureSlot | _Name | None = None
    occlusion_texture: TextureSlot | _Name | None = None
    occlusion_strength: _Number | None = None

    def __post_init__(self) -> None:
        object.__setattr__(self, "base_color", _vector(self.base_color, 4))
        object.__setattr__(self, "emissive", _vector(self.emissive))
        for key in ("metallic", "roughness", *(name for name, _ in _MATERIAL_FACTOR_DEFAULTS)):
            value: _Number | None = getattr(self, key)
            if value is not None:
                object.__setattr__(self, key, _coordinate(value))

    def _encode(self, values: _MaterialValues = _MaterialValues()) -> dict[str, object]:
        encoded: dict[str, object] = {
            "base_color": tuple(map(values.number, self.base_color)),
            "metallic": values.number(self.metallic),
            "roughness": values.number(self.roughness),
            "emissive": tuple(map(values.number, self.emissive)),
            "double_sided": values.reference(self.double_sided),
        }
        for key, default in _MATERIAL_FACTOR_DEFAULTS:
            factor: _Number | None = getattr(self, key)
            if factor is not None and (resolved := values.f32(factor)) != default:
                encoded[key] = resolved
        if self.unlit is not None and (unlit := values.reference(self.unlit)) is not False:
            encoded["unlit"] = unlit
        alpha = AlphaMode(self.alpha_mode) if isinstance(self.alpha_mode, str) else self.alpha_mode
        if alpha is not None and alpha.mode != "opaque":
            encoded["alpha_mode"] = alpha._encode(values)
        for key in _MATERIAL_TEXTURE_FIELDS:
            slot: TextureSlot | _Name | None = getattr(self, key)
            if slot is not None:
                encoded[key] = (slot if isinstance(slot, TextureSlot) else TextureSlot(slot))._encode(values)
        return encoded


@dataclass(frozen=True)
class Socket:
    """A named frame in the source definition's local coordinates."""

    name: str | ParamRef
    origin: abc.Sequence[_Number] = _ZERO
    up: abc.Sequence[_Number] = _UP
    forward: abc.Sequence[_Number] = _FORWARD

    def __post_init__(self) -> None:
        for key in ("origin", "up", "forward"):
            object.__setattr__(self, key, _vector(getattr(self, key)))


@dataclass(frozen=True)
class SocketRef:
    """An explicitly selected bounds anchor or named socket, including parameter references."""

    kind: Literal["anchor", "named"]
    name: _Name

    @staticmethod
    def anchor(name: _Name) -> SocketRef:
        """Select a built-in bounds anchor such as top_center or min_x."""
        return SocketRef("anchor", name)

    @staticmethod
    def named(name: _Name) -> SocketRef:
        """Select an authored socket, even when its name matches a built-in anchor."""
        return SocketRef("named", name)


@dataclass(frozen=True)
class Attach:
    """Mate a child to its parent's source geometry before applying the child's transform."""

    _json: str

    @staticmethod
    def on_top(gap: _Number = 0.0) -> Attach:
        return Attach(_json({"kind": "on_top", "gap": gap}))

    @staticmethod
    def socket(parent_socket: str | SocketRef, child_socket: str | SocketRef, gap: _Number = 0.0) -> Attach:
        """Align sockets or anchors. Use SocketRef.anchor() or SocketRef.named() for parameters."""
        return Attach(_json({"kind": "socket", "parent_socket": _socket_ref(parent_socket),
                             "child_socket": _socket_ref(child_socket), "gap": gap}))


@dataclass(frozen=True)
class Joint:
    """A joint's name, optional parent joint, and local bind transform."""

    name: _Name
    parent: _Name | None = None
    translate: abc.Sequence[_Number] = _ZERO
    rotate_deg: abc.Sequence[_Number] = _ZERO
    scale: abc.Sequence[_Number] = _ONE

    def __post_init__(self) -> None:
        for key in ("translate", "rotate_deg", "scale"):
            object.__setattr__(self, key, _vector(getattr(self, key)))

    def _encode(self) -> dict[str, object]:
        return {"name": self.name, "parent": self.parent, "transform": {
            "translate": self.translate, "rotate_deg": self.rotate_deg, "scale": self.scale,
        }}


@dataclass(frozen=True)
class Skeleton:
    """Reusable joint forest. Each skinned placement creates its own joint nodes."""

    joints: abc.Sequence[Joint]

    def __post_init__(self) -> None:
        object.__setattr__(self, "joints", tuple(self.joints))

    def _encode(self) -> dict[str, object]:
        return {"joints": self.joints}


@dataclass(frozen=True)
class SkinBind:
    """Bind a single mesh to a named skeleton and assign per-vertex weights."""

    _json: str

    @staticmethod
    def _strategy(skeleton: _Name, kind: str, **values: object) -> SkinBind:
        return SkinBind(_json({"skeleton": skeleton, "weights": {"kind": kind, **values}}))

    @staticmethod
    def rigid(skeleton: _Name, joint: _Name) -> SkinBind:
        return SkinBind._strategy(skeleton, "rigid", joint=joint)

    @staticmethod
    def axis_gradient(skeleton: _Name, axis: abc.Sequence[_Number], stops: abc.Sequence[tuple[_Number, _Name]],
                      *, smoothstep: _Flag = False) -> SkinBind:
        return SkinBind._strategy(skeleton, "axis_gradient", axis=_vector(axis),
                                  stops=[{"coord": coord, "joint": joint} for coord, joint in stops],
                                  smoothstep=smoothstep)

    @staticmethod
    def bone_proximity(skeleton: _Name, *, falloff: _Number = 2.0, max_influences: _Count = 4) -> SkinBind:
        return SkinBind._strategy(skeleton, "bone_proximity", falloff=falloff, max_influences=max_influences)

    @staticmethod
    def by_face_tag(skeleton: _Name, rules: abc.Mapping[str, _Name], fallback_joint: _Name) -> SkinBind:
        return SkinBind._strategy(skeleton, "by_face_tag", rules=dict(rules), fallback_joint=fallback_joint)


@dataclass(frozen=True)
class Motion:
    """Procedural motion targeting a named placement or an instance-qualified joint."""

    _json: str

    @staticmethod
    def _motion(kind: str, target: _Name, clip: _Name | None, **values: object) -> Motion:
        return Motion(_json({"kind": kind, "target": target, "clip": clip, **values}))

    @staticmethod
    def spin(target: _Name, clip: _Name | None = None, *, axis: abc.Sequence[_Number] = _UP,
             start_time: _Number = 0.0, duration: _Number = 1.0, start_angle_deg: _Number = 0.0,
             angle_deg: _Number = 360.0, max_step_deg: _Number = 45.0,
             extrapolation: _Extrapolation | ParamRef = "clamp") -> Motion:
        """Spin about the local axis relative to the authored orientation."""
        return Motion._motion("spin", target, clip, axis=_vector(axis), start_time=start_time,
                              duration=duration, start_angle_deg=start_angle_deg, angle_deg=angle_deg,
                              max_step_deg=max_step_deg, extrapolation=extrapolation)

    @staticmethod
    def oscillate(target: _Name, clip: _Name | None = None, *, channel: _OscillationChannel,
                  axis: abc.Sequence[_Number] = _UP, amplitude: _Number, cycles: _Number = 1.0,
                  start_time: _Number = 0.0, duration: _Number = 1.0, phase_deg: _Number = 0.0,
                  samples_per_cycle: _Count = 16, extrapolation: _Extrapolation | ParamRef = "clamp") -> Motion:
        """Oscillate one TRS channel around its authored value."""
        return Motion._motion("oscillate", target, clip, channel={"kind": channel, "axis": _vector(axis)},
                              amplitude=amplitude, cycles=cycles, start_time=start_time, duration=duration,
                              phase_deg=phase_deg, samples_per_cycle=samples_per_cycle, extrapolation=extrapolation)

    @staticmethod
    def orbit(target: _Name, clip: _Name | None = None, *, center: abc.Sequence[_Number] = _ZERO,
              axis: abc.Sequence[_Number] = _UP, start_time: _Number = 0.0, duration: _Number = 1.0,
              angle_deg: _Number = 360.0, orient_to_tangent: _Flag = False, samples: _Count = 24,
              extrapolation: _Extrapolation | ParamRef = "clamp") -> Motion:
        """Orbit a center in parent space from the target's authored translation."""
        return Motion._motion("orbit", target, clip, center=_vector(center), axis=_vector(axis),
                              start_time=start_time, duration=duration, angle_deg=angle_deg,
                              orient_to_tangent=orient_to_tangent, samples=samples, extrapolation=extrapolation)


@dataclass(frozen=True)
class FaceSelector:
    """A predicate on logical polygon faces."""

    _json: str

    @staticmethod
    def all() -> FaceSelector:
        return FaceSelector('"all"')

    @staticmethod
    def top() -> FaceSelector:
        """Match faces whose normals are within 15 degrees of +Y."""
        return FaceSelector('"top"')

    @staticmethod
    def bottom() -> FaceSelector:
        """Match faces whose normals are within 15 degrees of -Y."""
        return FaceSelector('"bottom"')

    @staticmethod
    def sides() -> FaceSelector:
        """Match faces whose normals are within 15 degrees of the XZ plane."""
        return FaceSelector('"sides"')

    @staticmethod
    def from_part(name: _Name) -> FaceSelector:
        """Match faces originating from the named definition."""
        return FaceSelector(_json({"from_part": name}))

    @staticmethod
    def facing(direction: abc.Sequence[_Number], angle_tol_deg: _Number = 15.0) -> FaceSelector:
        return FaceSelector(_json({"facing": {"dir": _vector(direction), "angle_tol_deg": angle_tol_deg}}))

    @staticmethod
    def in_box(min_pt: abc.Sequence[_Number], max_pt: abc.Sequence[_Number]) -> FaceSelector:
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
class EdgeWearSpec:
    """Blend exposed linear RGB, roughness, and metallic near convex edges in local meters."""

    wear_color: abc.Sequence[_Number]
    wear_roughness: _Number
    wear_metallic: _Number
    dihedral_threshold_deg: _Number
    wear_width_m: _Number
    intensity: _Number

    def __post_init__(self) -> None:
        object.__setattr__(self, "wear_color", _vector(self.wear_color, 3))


@dataclass(frozen=True)
class CavityAoSpec:
    """Bake cavity darkening and roughness with 4 to 32 rays per texel in local meters."""

    ao_darkening: _Number
    ao_roughness_boost: _Number
    ray_samples: _Count
    max_distance_m: _Number


@dataclass(frozen=True)
class RoughnessNoiseSpec:
    """Add periodic fBm roughness variation using persistence in thousandths."""

    scale: _Count
    octaves: _Count
    persistence_bp: _Count
    seed: _Count
    amplitude: _Number


@dataclass(frozen=True)
class DecalProjection:
    """A projection defined in the receiving geometry's local metric space."""

    _json: str

    @staticmethod
    def planar(origin: abc.Sequence[_Number], u_axis: abc.Sequence[_Number], v_axis: abc.Sequence[_Number],
               width_m: _Number, height_m: _Number, max_depth_m: _Number, *,
               front_facing_only: _Flag = True) -> DecalProjection:
        return DecalProjection(_json({"kind": "planar", "origin": _vector(origin), "u_axis": _vector(u_axis),
                                      "v_axis": _vector(v_axis), "width_m": width_m, "height_m": height_m,
                                      "max_depth_m": max_depth_m, "front_facing_only": front_facing_only}))

    @staticmethod
    def cylindrical(axis_origin: abc.Sequence[_Number], axis_dir: abc.Sequence[_Number],
                    zero_angle_dir: abc.Sequence[_Number], angular_span_deg: _Number, height_m: _Number,
                    min_radius_m: _Number, max_radius_m: _Number, *,
                    front_facing_only: _Flag = True) -> DecalProjection:
        return DecalProjection(_json({"kind": "cylindrical", "axis_origin": _vector(axis_origin),
                                      "axis_dir": _vector(axis_dir), "zero_angle_dir": _vector(zero_angle_dir),
                                      "angular_span_deg": angular_span_deg, "height_m": height_m,
                                      "min_radius_m": min_radius_m, "max_radius_m": max_radius_m,
                                      "front_facing_only": front_facing_only}))


@dataclass(frozen=True)
class DecalPattern:
    """A deterministic decal in normalized projection coordinates with straight linear RGBA."""

    _json: str

    @staticmethod
    def text(text: _Name, color: abc.Sequence[_Number], stroke_width: _Number, *,
             background: abc.Sequence[_Number] | None = None) -> DecalPattern:
        """Use the built-in stroke font for uppercase letters, digits, and supported symbols."""
        return DecalPattern(_json({"kind": "text", "text": text, "color": _vector(color, 4),
                                   "background": _vector(background, 4) if background is not None else None,
                                   "stroke_width": stroke_width}))

    @staticmethod
    def caution_stripes(color_a: abc.Sequence[_Number], color_b: abc.Sequence[_Number],
                        count: _Count, angle_deg: _Number) -> DecalPattern:
        return DecalPattern(_json({"kind": "caution_stripes", "color_a": _vector(color_a, 4),
                                   "color_b": _vector(color_b, 4), "count": count, "angle_deg": angle_deg}))

    @staticmethod
    def radial_dial(ticks: _Count, major_every: _Count, color: abc.Sequence[_Number],
                    inner_radius: _Number, outer_radius: _Number, *,
                    background: abc.Sequence[_Number] | None = None) -> DecalPattern:
        return DecalPattern(_json({"kind": "radial_dial", "ticks": ticks, "major_every": major_every,
                                   "color": _vector(color, 4), "inner_radius": inner_radius,
                                   "outer_radius": outer_radius,
                                   "background": _vector(background, 4) if background is not None else None}))

    @staticmethod
    def badge(border_color: abc.Sequence[_Number], fill_color: abc.Sequence[_Number], text: _Name,
              text_color: abc.Sequence[_Number]) -> DecalPattern:
        return DecalPattern(_json({"kind": "badge", "border_color": _vector(border_color, 4),
                                   "fill_color": _vector(fill_color, 4), "text": text,
                                   "text_color": _vector(text_color, 4)}))

    @staticmethod
    def polyline(points: abc.Sequence[abc.Sequence[_Number]], color: abc.Sequence[_Number], stroke_width: _Number, *,
                 closed: _Flag = False) -> DecalPattern:
        return DecalPattern(_json({"kind": "polyline", "points": [_vector(point, 2) for point in points],
                                   "closed": closed, "color": _vector(color, 4), "stroke_width": stroke_width}))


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
    parent: int | None = None
    attach: Attach | None = None
    skin: SkinBind | None = None

    def encode(self, recipe: _RecipeEncoder) -> dict[str, object]:
        placement: dict[str, object] = {
            "source": recipe.solid(self.solid),
            "name": self.name,
            "transform": {"translate": self.translate, "rotate_deg": self.rotate_deg, "scale": self.scale},
            "ground": self.ground,
            "material": recipe.material(self.material),
        }
        if self.attach is not None:
            placement["attach"] = self.attach
        if self.skin is not None:
            placement["skin"] = self.skin
        return placement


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


def _socket_ref(name: str | SocketRef) -> dict[str, _Name]:
    if isinstance(name, SocketRef):
        return {name.kind: name.name}
    if not isinstance(name, str):
        raise TypeError("parameterized socket selections require SocketRef.anchor(...) or SocketRef.named(...)")
    # Explicit named references remain available even for names matching anchors.
    if name.startswith("named:"):
        return {"named": name[6:]}
    anchors = ("center", "bottom_center", "top_center", "min_x", "max_x", "min_y", "max_y", "min_z", "max_z")
    return {"anchor": name} if name in anchors else {"named": name}


def _mating_names(target: _Name | None, child: _Name | None) -> dict[str, _Name]:
    return {key: name for key, name in (("target_name", target), ("child_name", child)) if name is not None}


@dataclass(frozen=True)
class AxisAlign:
    """Match two bounds anchors along one axis with a signed offset in meters."""

    source: AlignAnchor | ParamRef
    target: AlignAnchor | ParamRef
    offset: _Number = 0.0

    def _encode(self) -> dict[str, object]:
        result: dict[str, object] = {"source": self.source, "target": self.target}
        if self.offset != 0.0:
            result["offset"] = self.offset
        return result


@dataclass(frozen=True, eq=False)
class Solid:
    """An immutable, reusable expression in the procedural operation DAG."""

    _json: str
    _sources: tuple[tuple[str, Solid], ...] = ()
    _material: _MaterialRef | None = None
    _sockets: tuple[Socket, ...] = ()
    _radial: _FixedRadial | None = None
    _params: tuple[tuple[str, ParamDecl], ...] = ()
    _elide_zero_offset: bool = False
    _def_name: str | None = None

    @staticmethod
    def _op(op: str, **fields: object) -> Solid:
        return Solid(_json({"op": op, **fields}))

    def named(self, name: str) -> Solid:
        """Name this recipe definition for references such as from_part() and on_seam()."""
        if not isinstance(name, str):
            raise TypeError("definition name must be a string")
        if not name:
            raise ValueError("definition name must be nonempty")
        return replace(self, _def_name=name)

    @staticmethod
    def box(size: abc.Sequence[_Number]) -> Solid:
        return Solid._op("box", size=_vector(size))

    @staticmethod
    def chamfered_box(size: abc.Sequence[_Number], chamfer: _Number) -> Solid:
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
    def sweep(profile: Profile2D, path: Path3D | PathSpec, *, scale_end: _Number | None = None,
              profile_scale_curve: abc.Sequence[abc.Sequence[_Number]] | None = None) -> Solid:
        """Sweep with an end scale or (normalized arc length, scale) knots.

        Knots increase along the path from 0 to 1 and use positive scales. Closed
        paths require equal scales at the two ends of the curve.
        """
        if profile_scale_curve is None:
            return Solid._op("sweep", profile=profile, path=path, scale_end=scale_end)
        return Solid._op("sweep", profile=profile, path=path, scale_end=scale_end,
                         profile_scale_curve=[_vector(knot, 2) for knot in profile_scale_curve])

    @staticmethod
    def loft(sections: abc.Sequence[LoftSection], *, closed: bool | ParamRef = False,
             resample_segments: _Count | None = None) -> Solid:
        return Solid._op("loft", sections=[s._encode() for s in sections], closed=closed,
                         resample_segments=resample_segments)

    def shell(self, thickness: _Number, *, direction: Literal["inward", "outward", "centered"] = "inward",
              open_faces: FaceSelector | None = None, expect_count: _Count | None = None,
              expect_non_empty: bool = False) -> Solid:
        return self._derive("shell", thickness=thickness, direction=direction,
                            open_faces=json.loads(open_faces._json) if open_faces else None,
                            assertion=_assertion(expect_count, expect_non_empty))

    def inset_faces(self, selector: FaceSelector, distance: _Number, *, depth: _Number = 0.0,
                    individual: _Flag = False, expect_count: _Count | None = None,
                    expect_non_empty: bool = False) -> Solid:
        """Set selected faces back by a distance in meters and optionally displace their caps."""
        return self._derive("inset_faces", selector=json.loads(selector._json), distance=distance,
                            depth=depth, individual=individual, assertion=_assertion(expect_count, expect_non_empty))

    def extrude_faces(self, selector: FaceSelector, distance: _Number, *, scale: _Number = 1.0,
                      individual: _Flag = False, expect_count: _Count | None = None,
                      expect_non_empty: bool = False) -> Solid:
        """Displace selected faces by a signed distance in meters and optionally scale their caps."""
        return self._derive("extrude_faces", selector=json.loads(selector._json), distance=distance,
                            scale=scale, individual=individual, assertion=_assertion(expect_count, expect_non_empty))

    def deform(self, deform: DeformKind, *, segments: _Count | None = None) -> Solid:
        return self._derive("deform", deform=json.loads(deform._json), segments=segments)

    def bend(self, axis: _Axis, bend_axis: _Axis, angle_deg: _Number, *, segments: _Count | None = None) -> Solid:
        return self.deform(DeformKind.bend(axis, bend_axis, angle_deg), segments=segments)

    def twist(self, axis: _Axis, angle_deg: _Number, *, segments: _Count | None = None) -> Solid:
        return self.deform(DeformKind.twist(axis, angle_deg), segments=segments)

    def taper(self, axis: _Axis, scale_start: abc.Sequence[_Number], scale_end: abc.Sequence[_Number], *,
              segments: _Count | None = None) -> Solid:
        return self.deform(DeformKind.taper(axis, scale_start, scale_end), segments=segments)

    def bevel_edges(self, selector: EdgeSelector, width: _Number, *, segments: _Count = 1,
                    expect_count: _Count | None = None, expect_non_empty: bool = False) -> Solid:
        return self._derive("bevel_edges", selector=json.loads(selector._json), width=width, segments=segments,
                            assertion=_assertion(expect_count, expect_non_empty))

    def subdivide(self, levels: _Count, *, scheme: Literal["catmull_clark", "loop"] | ParamRef = "catmull_clark",
                  creases: abc.Sequence[CreaseRule] = (), smooth_normals: _Flag = True) -> Solid:
        """Subdivide the logical surface using optional semi-sharp edge creases."""
        return self._derive("subdivide", levels=levels, scheme=scheme, creases=tuple(creases),
                            smooth_normals=smooth_normals)

    @staticmethod
    def revolve(points_rz: abc.Sequence[abc.Sequence[_Number]], segments: _Count = 32) -> Solid:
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

    def auto_uv(self, *, angle_threshold_deg: _Number = 45.0, resolution: _Count = 1024, gutter_px: _Count = 4) -> Solid:
        """Pack UV0 charts with uniform local-metric scaling and pixel gutters."""
        return self._derive("auto_uv", angle_threshold_deg=angle_threshold_deg, resolution=resolution,
                            gutter_px=gutter_px)

    def bake_surface_maps(self, *, resolution: _Count = 256, gutter_px: _Count = 4,
                          edge_wear: EdgeWearSpec | None = None, cavity_ao: CavityAoSpec | None = None,
                          micro_roughness_noise: RoughnessNoiseSpec | None = None) -> Solid:
        """Bake local-space wear, cavity occlusion, and roughness into base color and packed ORM maps."""
        return self._derive("bake_surface_maps", resolution=resolution, gutter_px=gutter_px, edge_wear=edge_wear,
                            cavity_ao=cavity_ao, micro_roughness_noise=micro_roughness_noise)

    def project_decal(self, projection: DecalProjection, pattern: DecalPattern, *,
                      face_selector: FaceSelector | None = None, resolution: _Count = 256, gutter_px: _Count = 4) -> Solid:
        """Composite a decal over base color on faces selected in the local space of the source."""
        return self._derive("project_decal", projection=projection, pattern=pattern, resolution=resolution,
                            gutter_px=gutter_px, face_selector=json.loads((face_selector or FaceSelector.all())._json))

    def condition_external(self, steps: abc.Sequence[abc.Mapping[str, object]]) -> Solid:
        """Apply ordered Recipe v1 cleanup step records to an external part."""
        return self._derive("condition_external", steps=[dict(step) for step in steps])

    def fit_bounds(self, *, target_extent_m: _Number | None = None,
                   fit_box_m: abc.Sequence[_Number] | None = None,
                   center_xz: _Flag = True, ground_y: _Flag = True) -> Solid:
        """Uniformly fit evaluated geometry to a target extent or a box in meters."""
        return self._derive("fit_bounds", target_extent_m=target_extent_m,
                            fit_box_m=_vector(fit_box_m) if fit_box_m is not None else None,
                            center_xz=center_xz, ground_y=ground_y)

    def collision_proxy(self, *, kind: Literal["box", "capsule"] | ParamRef = "box",
                        margin_m: _Number = 0.0, segments: _Count = 16) -> Solid:
        """Build a closed proxy around the evaluated geometry with a margin in meters."""
        return replace(self._derive("collision_proxy", kind=kind, margin_m=margin_m, segments=segments),
                       _sockets=())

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

    def transform(self, translate: abc.Sequence[_Number] = _ZERO, rotate_deg: abc.Sequence[_Number] = _ZERO,
                  scale: abc.Sequence[_Number] = _ONE) -> Solid:
        return self._derive("transform", transform={"translate": _vector(translate),
                            "rotate_deg": _vector(rotate_deg), "scale": _vector(scale)})

    def align(self, target: Solid, *, x: AxisAlign | None = None, y: AxisAlign | None = None,
              z: AxisAlign | None = None) -> Solid:
        """Translate this solid using evaluated bounds on the supplied axes."""
        axes = {axis: rule._encode() for axis, rule in (("x", x), ("y", y), ("z", z)) if rule is not None}
        if not axes:
            raise ValueError("align requires at least one of x, y, or z")
        return replace(Solid._op("align", **axes), _sources=(("source", self), ("target", target)),
                       _sockets=self._sockets)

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

    def array_linear(self, count: _Count, step: abc.Sequence[_Number]) -> Solid:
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
        if isinstance(radius, _Symbol):
            source = replace(source, _elide_zero_offset=True)
        return replace(source._derive("array_radial", count=count, axis=axes[axis], angle_deg=360.0), _sockets=())

    def with_socket(self, name: str | ParamRef, origin: abc.Sequence[_Number], up: abc.Sequence[_Number] = _UP,
                    forward: abc.Sequence[_Number] = _FORWARD) -> Solid:
        sockets = self._sockets + (Socket(name, origin, up, forward),)
        # DefineSockets replaces the socket table in the kernel. Retain all authored frames.
        source = self._sources[0][1] if json.loads(self._json)["op"] == "define_sockets" else self
        result = source._derive("define_sockets", sockets=sockets)
        return replace(result, _sockets=sockets, _params=self._params)

    def place_on_top(self, top: Solid, offset: abc.Sequence[_Number] = _ZERO, *,
                     target_name: _Name | None = None, child_name: _Name | None = None) -> Solid:
        """Assemble using the bounds anchors and an additional vertical gap."""
        x, y, z = _vector(offset)
        if x or z:
            raise ValueError("Recipe v1 place_on_top supports only a vertical offset")
        names = _mating_names(target_name, child_name)
        return replace(Solid._op("place_on_top", gap=y, **names), _sources=(("target", self), ("child", top)))

    def attach(self, base_socket: str | SocketRef, child: Solid, child_socket: str | SocketRef, *,
               target_name: _Name | None = None, child_name: _Name | None = None) -> Solid:
        """Align sockets or anchors. Use SocketRef for parameterized selections."""
        return replace(Solid._op("attach_socket", target_socket=_socket_ref(base_socket),
                                 child_socket=_socket_ref(child_socket), **_mating_names(target_name, child_name)),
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
        smooth_angle_deg: float = 45.0, normal_weighting: NormalWeighting = "triangle_area",
        check_coarse_overlap: bool = False, embed_mating_metadata: bool = False,
        assets: abc.Mapping[str, Scene] | None = None,
        cancellation: CancellationToken | None = None,
    ) -> CompiledModel:
        return Assembly(name).add(self).compile(
            params=params, budget=budget, engine=engine, validate_f32_precision=validate_f32_precision,
            smooth_angle_deg=smooth_angle_deg, normal_weighting=normal_weighting,
            check_coarse_overlap=check_coarse_overlap, embed_mating_metadata=embed_mating_metadata,
            assets=assets, cancellation=cancellation,
        )


@dataclass(frozen=True)
class Assembly:
    """Ordered scene placements and animation tracks with shared definitions."""

    name: str | ParamRef | None = None
    _placements: tuple[_Placement, ...] = field(default=(), repr=False)
    _animations: tuple[str, ...] = field(default=(), repr=False)

    params: abc.Mapping[str, ParamDecl] = field(default_factory=dict, hash=False)
    _motions: tuple[Motion, ...] = field(default=(), repr=False)
    _skeletons: tuple[tuple[str, Skeleton], ...] = field(default=(), repr=False)
    _textures: tuple[tuple[str, Texture], ...] = field(default=(), repr=False)

    def __post_init__(self) -> None:
        object.__setattr__(self, "params", MappingProxyType(dict(self.params)))

    def __getstate__(self) -> dict[str, object]:
        return {**vars(self), "params": dict(self.params)}

    def __setstate__(self, state: dict[str, object]) -> None:
        if "_roots" in state:
            state = {**state, "_placements": state["_roots"]}
            del state["_roots"]
        for name, value in {"params": {}, **state}.items():
            object.__setattr__(self, name, value)
        self.__post_init__()

    def add(self, solid: Solid, *, name: str | ParamRef | None = None, translate: abc.Sequence[_Number] = _ZERO,
            rotate_deg: abc.Sequence[_Number] = _ZERO, scale: abc.Sequence[_Number] = _ONE, ground: bool | ParamRef = False,
            material: Material | None = None, parent: str | None = None, attach: Attach | None = None,
            skin: SkinBind | None = None) -> Assembly:
        """Place a root or add a child using a previously registered literal placement name.

        The parent is selected when add() is called. Parameterized placement names
        cannot be used as parent identifiers.
        """
        parent_index = None
        if parent is not None:
            if not isinstance(parent, str):
                raise TypeError("parent must be a literal registered placement name")
            matches = [index for index, placement in enumerate(self._placements) if placement.name == parent]
            if not matches:
                raise ValueError(f"unknown parent placement {parent!r}")
            if len(matches) != 1:
                raise ValueError(f"ambiguous parent placement {parent!r}")
            parent_index = matches[0]
        if attach is not None and (parent_index is None or ground is True):
            raise ValueError("attach requires a parent and cannot be combined with ground=True")
        placement = _Placement(solid, name, _vector(translate), _vector(rotate_deg), _vector(scale), ground,
                               _MaterialRef(material) if material is not None else None,
                               parent_index, attach, skin)
        return replace(self, _placements=self._placements + (placement,))

    def add_skeleton(self, name: str, skeleton: Skeleton) -> Assembly:
        """Register a named skeleton without instantiating its joints."""
        if any(existing == name for existing, _ in self._skeletons):
            raise ValueError(f"duplicate skeleton {name!r}")
        return replace(self, _skeletons=self._skeletons + ((name, skeleton),))

    def add_texture(self, name: str, texture: Texture) -> Assembly:
        """Register a named image for use in material texture slots."""
        if any(existing == name for existing, _ in self._textures):
            raise ValueError(f"duplicate texture {name!r}")
        return replace(self, _textures=self._textures + ((name, texture),))

    def _add_track(self, target: _Name, clip: _Name | None, timestamps: abc.Sequence[_Number],
                   values: abc.Mapping[str, object], interpolation: _Interpolation | ParamRef) -> Assembly:
        track = _json({"clip": clip, "target": target, "timestamps": timestamps, "values": values,
                       "interpolation": interpolation})
        return replace(self, _animations=self._animations + (track,))

    def add_animation(self, target_node: str | ParamRef, name: str | ParamRef, channel: Literal["translation", "rotation", "scale"],
                      keyframes: abc.Sequence[tuple[_Number, abc.Sequence[_Number]]]) -> Assembly:
        """Add a named clip track. Rotation samples are XYZW quaternions."""
        timestamps = [time for time, _ in keyframes]
        values = [_vector(value, 4 if channel == "rotation" else 3) for _, value in keyframes]
        return self._add_track(target_node, name, timestamps, {channel: values},
                               "slerp" if channel == "rotation" else "linear")

    def add_axis_angle_animation(self, target_node: _Name, clip: _Name | None, axis: abc.Sequence[_Number],
                                 keyframes: abc.Sequence[tuple[_Number, _Number]], *,
                                 interpolation: _Interpolation | ParamRef = "slerp") -> Assembly:
        """Add unwrapped angle samples in degrees about a local axis."""
        return self._add_track(target_node, clip, [time for time, _ in keyframes], {
            "axis_angle_deg": {"axis": _vector(axis), "angles_deg": [angle for _, angle in keyframes]},
        }, interpolation)

    def add_euler_animation(self, target_node: _Name, clip: _Name | None,
                            keyframes: abc.Sequence[tuple[_Number, abc.Sequence[_Number]]], *,
                            order: _EulerOrder | ParamRef = "xyz",
                            interpolation: _Interpolation | ParamRef = "slerp") -> Assembly:
        """Add unwrapped XYZ angles in degrees, composed in an intrinsic Euler order."""
        return self._add_track(target_node, clip, [time for time, _ in keyframes], {
            "euler_deg": {"order": order, "values": [_vector(value) for _, value in keyframes]},
        }, interpolation)

    def add_motion(self, motion: Motion) -> Assembly:
        """Append a procedural motion to its selected clip."""
        return replace(self, _motions=self._motions + (motion,))

    def add_spin(self, target_node: _Name, clip: _Name | None = None, *, axis: abc.Sequence[_Number] = _UP,
                 start_time: _Number = 0.0, duration: _Number = 1.0, start_angle_deg: _Number = 0.0,
                 angle_deg: _Number = 360.0, max_step_deg: _Number = 45.0,
                 extrapolation: _Extrapolation | ParamRef = "clamp") -> Assembly:
        """Spin a placement or joint about its local axis."""
        return self.add_motion(Motion.spin(target_node, clip, axis=axis, start_time=start_time,
                                           duration=duration, start_angle_deg=start_angle_deg, angle_deg=angle_deg,
                                           max_step_deg=max_step_deg, extrapolation=extrapolation))

    def add_oscillate(self, target_node: _Name, clip: _Name | None = None, *, channel: _OscillationChannel,
                      axis: abc.Sequence[_Number] = _UP, amplitude: _Number, cycles: _Number = 1.0,
                      start_time: _Number = 0.0, duration: _Number = 1.0, phase_deg: _Number = 0.0,
                      samples_per_cycle: _Count = 16, extrapolation: _Extrapolation | ParamRef = "clamp") -> Assembly:
        """Oscillate one channel about its authored value."""
        return self.add_motion(Motion.oscillate(target_node, clip, channel=channel, axis=axis, amplitude=amplitude,
                                               cycles=cycles, start_time=start_time, duration=duration,
                                               phase_deg=phase_deg, samples_per_cycle=samples_per_cycle,
                                               extrapolation=extrapolation))

    def add_orbit(self, target_node: _Name, clip: _Name | None = None, *, center: abc.Sequence[_Number] = _ZERO,
                  axis: abc.Sequence[_Number] = _UP, start_time: _Number = 0.0, duration: _Number = 1.0,
                  angle_deg: _Number = 360.0, orient_to_tangent: _Flag = False, samples: _Count = 24,
                  extrapolation: _Extrapolation | ParamRef = "clamp") -> Assembly:
        """Orbit a parent-space point while optionally following the path tangent."""
        return self.add_motion(Motion.orbit(target_node, clip, center=center, axis=axis,
                                           start_time=start_time, duration=duration, angle_deg=angle_deg,
                                           orient_to_tangent=orient_to_tangent, samples=samples,
                                           extrapolation=extrapolation))

    def _encode_placements(self, encoder: _RecipeEncoder) -> list[dict[str, object]]:
        children: dict[int | None, list[int]] = {}
        depths: list[int] = []
        for index, placement in enumerate(self._placements):
            children.setdefault(placement.parent, []).append(index)
            depths.append(1 if placement.parent is None else depths[placement.parent] + 1)
        encoder.check_budget(placement_depth=max(depths, default=0))
        roots: list[dict[str, object]] = []
        pending = [(index, roots) for index in reversed(children.get(None, []))]
        while pending:
            index, siblings = pending.pop()
            encoded = self._placements[index].encode(encoder)
            siblings.append(encoded)
            if index in children:
                descendants: list[dict[str, object]] = []
                encoded["children"] = descendants
                pending.extend((child, descendants) for child in reversed(children[index]))
        return roots

    def _recipe_json(self, budget: ModelBudget | None = None, *, template: bool = False) -> str:
        return self._encode_recipe(_RecipeEncoder(budget, len(self._placements), self.params), template=template)

    def _encode_recipe(self, encoder: _RecipeEncoder, *, template: bool = False) -> str:
        encoder.reserve_def_names(placement.solid for placement in self._placements)
        roots = self._encode_placements(encoder)
        encoded = _json({
            "schema_version": 1,
            **({"params": encoder.params} if template or encoder.params else {}),
            "name": self.name,
            "defs": encoder.defs,
            "materials": encoder.materials,
            "roots": roots,
            "animations": [json.loads(track) for track in self._animations],
            **({"motions": self._motions} if self._motions else {}),
            **({"skeletons": dict(self._skeletons)} if self._skeletons else {}),
            **({"textures": dict(self._textures)} if self._textures else {}),
        })
        # ASCII JSON has one UTF-8 byte per character, including escaped names.
        encoder.check_budget(recipe_bytes=len(encoded))
        return encoded

    def to_template_json(self) -> str:
        return self._recipe_json(template=True)

    def _recipe_for_resolution(self, params: _Params | None,
                               budget: ModelBudget | None = None) -> tuple[str, _Params | None]:
        encoder = _RecipeEncoder(budget, len(self._placements), self.params)
        encoded = self._encode_recipe(encoder)
        if not encoder.params:
            return encoded, params
        snapshot = _ParameterSnapshot(params) if params is not None else None
        canonical, _ = _native.canonicalize_recipe_json(encoded, params=snapshot, budget=budget)
        params = snapshot.captured if snapshot is not None else None
        # Assign IDs using concrete values while retaining the bounded template fields
        # for the native compiler's final resolution pass.
        concrete = encoder.resolved(len(self._placements), json.loads(canonical)["defs"], params)
        return self._encode_recipe(concrete), params

    def _canonical_recipe(self, params: _Params | None) -> tuple[str, str]:
        encoded, overrides = self._recipe_for_resolution(params)
        return _native.canonicalize_recipe_json(encoded, params=overrides)

    def to_recipe_json(self, *, params: _Params | None = None) -> str:
        return self._canonical_recipe(params)[0]

    def digest(self, *, params: _Params | None = None) -> str:
        return self._canonical_recipe(params)[1]

    def compile(
        self, *, params: _Params | None = None, budget: ModelBudget | None = None, engine: Literal["auto", "exact", "robust"] = "auto",
        validate_f32_precision: bool = False, smooth_angle_deg: float = 45.0,
        normal_weighting: NormalWeighting = "triangle_area", check_coarse_overlap: bool = False,
        embed_mating_metadata: bool = False, assets: abc.Mapping[str, Scene] | None = None, cancellation: CancellationToken | None = None,
    ) -> CompiledModel:
        if cancellation is not None and cancellation.is_cancelled:
            # Native code constructs the structured cancellation error before parsing.
            return _native.compile_recipe_json("", cancellation=cancellation)
        encoded, overrides = self._recipe_for_resolution(params, budget)
        return _native.compile_recipe_json(
            encoded, params=overrides, budget=budget, engine=engine,
            validate_f32_precision=validate_f32_precision, smooth_angle_deg=smooth_angle_deg,
            normal_weighting=normal_weighting, check_coarse_overlap=check_coarse_overlap,
            embed_mating_metadata=embed_mating_metadata, assets=assets, cancellation=cancellation,
        )


class _RecipeEncoder:
    """Deterministic postorder names and structural sharing for each serialization."""

    def __init__(self, budget: ModelBudget | None, placements: int, params: abc.Mapping[str, ParamDecl], *,
                 resolved_defs: abc.Mapping[Solid, dict[str, object]] | None = None,
                 resolved_materials: abc.Mapping[str, str] | None = None) -> None:
        self.params = dict(params)
        self.budget = budget
        self._placements = placements
        self.defs: dict[str, dict[str, object]] = {}
        self.materials: dict[str, Material] = {}
        self._material_values: dict[str, str] = {}
        self._seen: dict[Solid, str] = {}
        self._definitions: dict[tuple[str | None, str], str] = {}
        self._radials: dict[tuple[str | None, str, _FixedRadial], str] = {}
        self._reserved_def_names: set[str] = set()
        self._next_def_index = 0
        self._resolved_defs = resolved_defs
        self._resolved_materials = resolved_materials or {}
        self.check_budget()

    def reserve_def_names(self, roots: abc.Iterable[Solid]) -> None:
        # A later explicit definition can claim a name that would otherwise be generated earlier.
        pending = list(roots)
        visited: set[Solid] = set()
        while pending:
            node = pending.pop()
            if node in visited:
                continue
            self.check_budget(new_defs=len(visited) + 1)
            visited.add(node)
            if node._def_name is not None:
                self._reserved_def_names.add(node._def_name)
            pending.extend(source for _, source in node._sources)

    def _auto_def_name(self) -> str:
        while True:
            name = f"def_{self._next_def_index}"
            self._next_def_index += 1
            if name not in self._reserved_def_names:
                return name

    def resolved(self, placements: int, defs: abc.Mapping[str, dict[str, object]],
                 params: _Params | None) -> _RecipeEncoder:
        # Use native f64 fields to resolve the material markers at the same precision
        # used to name literal materials, before the recipe narrows factors to f32.
        markers: dict[_Symbol, None] = {}

        def record_number(value: _Number) -> _Number:
            if isinstance(value, _Symbol):
                markers[value] = None
            return value

        gather = _MaterialValues(number=record_number)
        for material in self.materials.values():
            material._encode(gather)
        numbers: dict[_Symbol, float] = {}
        if markers:
            probe = _json({"schema_version": 1, "params": self.params, "animations": [
                {"target": "", "timestamps": list(markers), "values": {"translation": []}},
            ]})
            canonical, _ = _native.canonicalize_recipe_json(probe, params=params, budget=self.budget)
            numbers = dict(zip(markers, json.loads(canonical)["animations"][0]["timestamps"]))

        def resolve_number(value: _Number) -> _Number:
            return (numbers[value] or 0.0) if isinstance(value, _Symbol) else value

        values = _MaterialValues(
            number=resolve_number,
            params={**{name: decl.default for name, decl in self.params.items()}, **(params or {})},
        )
        materials = {
            _json(material, sort_keys=True): _json(material._encode(values), sort_keys=True)
            for material in self.materials.values()
        }
        return _RecipeEncoder(
            self.budget, placements, self.params,
            resolved_defs={solid: defs[name] for solid, name in self._seen.items()},
            resolved_materials=materials,
        )

    def check_budget(self, *, new_defs: int = 0, new_placements: int = 0,
                     recipe_bytes: int = 0, placement_depth: int = 0) -> None:
        placements = self._placements + new_placements
        _native._check_model_encoding(
            len(self.defs) + new_defs + placements, placements, recipe_bytes, budget=self.budget,
            placement_depth=placement_depth,
        )

    def material(self, ref: _MaterialRef | None) -> str | None:
        if ref is None:
            return None
        encoded = _json(ref.value, sort_keys=True)
        value = self._resolved_materials.get(encoded, encoded)
        if ref.name is not None:
            name = ref.name
        else:
            for name, existing in self._material_values.items():
                if existing == value:
                    return name
            # Use a content-derived name to avoid collisions with traversal-order IDs.
            name = "material_" + hashlib.sha256(value.encode()).hexdigest()
        if name in self._material_values and self._material_values[name] != value:
            raise ValueError(f"conflicting material definition {name!r}")
        self._material_values[name] = value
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
                if self.params.setdefault(name, declaration)._identity() != declaration._identity():
                    raise ValueError(f"conflicting parameter declaration {name!r}")
            fields: dict[str, object] = json.loads(node._json)
            concrete = fields if self._resolved_defs is None else self._resolved_defs[node]
            if node._elide_zero_offset and node._def_name is None and self._resolved_defs is not None:
                transform = cast(abc.Mapping[str, abc.Sequence[float]], concrete["transform"])
                if not any(transform["translate"]):
                    self._seen[node] = self._seen[node._sources[0][1]]
                    continue

            references: dict[str, object] = {}
            radial = node._radial
            if radial is not None:
                source = node._sources[0][1]
                radial_key = (node._def_name, self._seen[source], radial)
                if radial_key in self._radials:
                    self._seen[node] = self._radials[radial_key]
                    continue
                if radial.count < 0:
                    raise OverflowError("radial array count must be nonnegative")
                self.check_budget(new_defs=1, new_placements=radial.count)
                references["children"] = radial.placements(source, self)
            else:
                references.update((key, self._seen[source]) for key, source in node._sources)
            if node._material is not None:
                references["material"] = self.material(node._material)
            definition: object = {**concrete, **references}
            if node._def_name is not None:
                definition = _normalize_definition_numbers(definition)
            key = (node._def_name, _json(definition, sort_keys=True))
            if key not in self._definitions:
                name = self._auto_def_name() if node._def_name is None else node._def_name
                if name in self.defs:
                    raise ValueError(f"conflicting definition {name!r}")
                if radial is None:
                    self.check_budget(new_defs=1)
                else:
                    self._placements += radial.count
                fields.update(references)
                self.defs[name] = fields
                self._definitions[key] = name
            self._seen[node] = self._definitions[key]
            if radial is not None:
                self._radials[radial_key] = self._seen[node]
        return self._seen[solid]

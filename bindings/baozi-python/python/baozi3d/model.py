"""Immutable algebraic modeling expressions backed by the canonical Recipe v1 compiler.

All lengths are in meters, rotations in degrees, and the up axis is +Y. Geometry
is evaluated only by the native compiler. External asset references are resolved
exclusively from the scenes supplied to compile().
"""
from __future__ import annotations

import hashlib
import json
import math
from dataclasses import asdict, dataclass, field, replace
from typing import Literal, Sequence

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
    "Assembly", "BaoziModelError", "CompiledModel", "FaceSelector", "Material",
    "ModelBudget", "ModelDiagnostic", "Profile2D", "Socket", "Solid",
]

_ZERO = (0.0, 0.0, 0.0)
_ONE = (1.0, 1.0, 1.0)
_UP = (0.0, 1.0, 0.0)
_FORWARD = (0.0, 0.0, 1.0)


def _vector(values: Sequence[float], length: int = 3) -> tuple[float, ...]:
    result = tuple(float(value) for value in values)
    if len(result) != length:
        raise ValueError(f"expected {length} coordinates")
    if not all(math.isfinite(value) for value in result):
        raise ValueError("coordinates must be finite")
    return tuple(value if value != 0 else 0.0 for value in result)


@dataclass(frozen=True)
class Material:
    """Linear PBR material factors."""

    base_color: Sequence[float] = (0.8, 0.8, 0.8, 1.0)
    metallic: float = 0.0
    roughness: float = 0.5
    emissive: Sequence[float] = _ZERO
    double_sided: bool = False

    def __post_init__(self) -> None:
        object.__setattr__(self, "base_color", _vector(self.base_color, 4))
        object.__setattr__(self, "emissive", _vector(self.emissive))
        object.__setattr__(self, "metallic", float(self.metallic) or 0.0)
        object.__setattr__(self, "roughness", float(self.roughness) or 0.0)


@dataclass(frozen=True)
class Socket:
    """A named frame in the source definition's local coordinates."""

    name: str
    origin: Sequence[float] = _ZERO
    up: Sequence[float] = _UP
    forward: Sequence[float] = _FORWARD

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
    def facing(direction: Sequence[float], angle_tol_deg: float = 15.0) -> FaceSelector:
        return FaceSelector(json.dumps({"facing": {"dir": _vector(direction), "angle_tol_deg": angle_tol_deg}}))

    @staticmethod
    def in_box(min_pt: Sequence[float], max_pt: Sequence[float]) -> FaceSelector:
        return FaceSelector(json.dumps({"in_box": {"min": _vector(min_pt), "max": _vector(max_pt)}}))

    @staticmethod
    def tag(name: str) -> FaceSelector:
        return FaceSelector(json.dumps({"tag": name}))

    @staticmethod
    def area_gt(min_area: float) -> FaceSelector:
        return FaceSelector(json.dumps({"area_gt": min_area}))

    def __and__(self, other: FaceSelector) -> FaceSelector:
        return FaceSelector(json.dumps({"and": [json.loads(self._json), json.loads(other._json)]}))

    def __or__(self, other: FaceSelector) -> FaceSelector:
        return FaceSelector(json.dumps({"or": [json.loads(self._json), json.loads(other._json)]}))

    def __invert__(self) -> FaceSelector:
        return FaceSelector(json.dumps({"not": json.loads(self._json)}))


@dataclass(frozen=True)
class _MaterialRef:
    value: Material
    name: str | None = None


@dataclass(frozen=True)
class _Placement:
    solid: Solid
    name: str | None = None
    translate: tuple[float, ...] = _ZERO
    rotate_deg: tuple[float, ...] = _ZERO
    scale: tuple[float, ...] = _ONE
    ground: bool = False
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

    @staticmethod
    def _op(op: str, **fields: object) -> Solid:
        return Solid(json.dumps({"op": op, **fields}, allow_nan=False))

    @staticmethod
    def box(size: Sequence[float]) -> Solid:
        return Solid._op("box", size=_vector(size))

    @staticmethod
    def chamfered_box(size: Sequence[float], chamfer: float) -> Solid:
        return Solid._op("chamfered_box", size=_vector(size), chamfer=chamfer)

    @staticmethod
    def cylinder(radius: float, height: float, segments: int = 32, radius_top: float | None = None) -> Solid:
        return Solid._op("cylinder", radius_bottom=radius, radius_top=radius if radius_top is None else radius_top,
                         height=height, segments=segments)

    @staticmethod
    def cone(radius: float, height: float, segments: int = 32) -> Solid:
        return Solid._op("cone", radius=radius, height=height, segments=segments)

    @staticmethod
    def sphere(radius: float, segments_u: int = 24, segments_v: int = 16) -> Solid:
        return Solid._op("sphere", radius=radius, segments_u=segments_u, segments_v=segments_v)

    @staticmethod
    def capsule(radius: float, cylinder_height: float, segments_u: int = 24, segments_v: int = 12) -> Solid:
        return Solid._op("capsule", radius=radius, cylinder_height=cylinder_height,
                         segments_u=segments_u, segments_v=segments_v)

    @staticmethod
    def torus(major_radius: float, minor_radius: float, major_segments: int = 32, minor_segments: int = 16) -> Solid:
        return Solid._op("torus", major_radius=major_radius, minor_radius=minor_radius,
                         major_segments=major_segments, minor_segments=minor_segments)

    @staticmethod
    def extrude(profile: Profile2D, height: float, top_chamfer: float | None = None,
                bottom_chamfer: float | None = None) -> Solid:
        return Solid._op("extrude", profile={"outer": profile.outer, "holes": profile.holes},
                         height=height, top_chamfer=top_chamfer, bottom_chamfer=bottom_chamfer)

    @staticmethod
    def revolve(points_rz: Sequence[Sequence[float]], segments: int = 32) -> Solid:
        return Solid._op("revolve", points_rz=[_vector(point, 2) for point in points_rz], segments=segments)

    @staticmethod
    def external_part(asset_ref: str) -> Solid:
        return Solid._op("external_part", logical_ref=asset_ref)

    @staticmethod
    def external_solid(asset_ref: str, node_filter: str | None = None, material: Material | None = None) -> Solid:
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

    def translate(self, x: float, y: float, z: float) -> Solid:
        return self.transform(translate=(x, y, z))

    def rotate(self, rx: float, ry: float, rz: float) -> Solid:
        return self.transform(rotate_deg=(rx, ry, rz))

    def scale(self, sx: float, sy: float | None = None, sz: float | None = None) -> Solid:
        return self.transform(scale=(sx, sx if sy is None else sy, sx if sz is None else sz))

    def transform(self, translate: Sequence[float] = _ZERO, rotate_deg: Sequence[float] = _ZERO,
                  scale: Sequence[float] = _ONE) -> Solid:
        return self._derive("transform", transform={"translate": _vector(translate),
                            "rotate_deg": _vector(rotate_deg), "scale": _vector(scale)})

    def mirror(self, plane: str) -> Solid:
        axis = {"x": "x", "y": "y", "z": "z", "yz": "x", "xz": "y", "xy": "z"}.get(plane.lower())
        if axis is None:
            raise ValueError("mirror plane must be x, y, z, yz, xz, or xy")
        return self._derive("mirror", axis=axis)

    def paint(self, material: Material, selector: FaceSelector | None = None, name: str | None = None) -> Solid:
        result = self._derive("paint_material", selector=json.loads((selector or FaceSelector.all())._json))
        return replace(result, _material=_MaterialRef(material, name))

    def tag(self, tag: str, selector: FaceSelector) -> Solid:
        return self._derive("tag_faces", tag=tag, selector=json.loads(selector._json))

    def array_linear(self, count: int, step: Sequence[float]) -> Solid:
        return replace(self._derive("array_linear", count=count, step=_vector(step)), _sockets=())

    def array_radial(self, count: int, axis: str = "y", radius: float = 0.0, rotate_items: bool = True) -> Solid:
        axis = axis.lower()
        axes = {"x": (1, 0, 0), "y": (0, 1, 0), "z": (0, 0, 1)}
        if axis not in axes:
            raise ValueError("radial axis must be x, y, or z")
        if not rotate_items:
            return replace(Solid._op("group"), _sources=(("source", self),), _radial=_FixedRadial(count, axis, radius))
        source = self.translate(*_radial_offset(axis, radius, 0.0)) if radius else self
        return replace(source._derive("array_radial", count=count, axis=axes[axis], angle_deg=360.0), _sockets=())

    def with_socket(self, name: str, origin: Sequence[float], up: Sequence[float] = _UP,
                    forward: Sequence[float] = _FORWARD) -> Solid:
        sockets = self._sockets + (Socket(name, origin, up, forward),)
        # DefineSockets replaces the socket table in the kernel. Retain all authored frames.
        source = self._sources[0][1] if json.loads(self._json)["op"] == "define_sockets" else self
        result = source._derive("define_sockets", sockets=[asdict(socket) for socket in sockets])
        return replace(result, _sockets=sockets)

    def place_on_top(self, top: Solid, offset: Sequence[float] = _ZERO) -> Solid:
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

    def to_recipe_json(self, name: str | None = None) -> str:
        return Assembly(name).add(self).to_recipe_json()

    def digest(self, name: str | None = None) -> str:
        return Assembly(name).add(self).digest()

    def compile(
        self, *, name: str | None = None, budget: ModelBudget | None = None,
        engine: Literal["auto", "exact", "robust"] = "auto", validate_f32_precision: bool = False,
        smooth_angle_deg: float = 45.0, check_coarse_overlap: bool = False,
        assets: dict[str, Scene] | None = None,
        cancellation: CancellationToken | None = None,
    ) -> CompiledModel:
        return Assembly(name).add(self).compile(
            budget=budget, engine=engine, validate_f32_precision=validate_f32_precision,
            smooth_angle_deg=smooth_angle_deg, check_coarse_overlap=check_coarse_overlap,
            assets=assets, cancellation=cancellation,
        )


@dataclass(frozen=True)
class Assembly:
    """Ordered scene placements and animation tracks with shared definitions."""

    name: str | None = None
    _roots: tuple[_Placement, ...] = field(default=(), repr=False)
    _animations: tuple[str, ...] = field(default=(), repr=False)

    def add(self, solid: Solid, *, name: str | None = None, translate: Sequence[float] = _ZERO,
            rotate_deg: Sequence[float] = _ZERO, scale: Sequence[float] = _ONE, ground: bool = False,
            material: Material | None = None) -> Assembly:
        placement = _Placement(solid, name, _vector(translate), _vector(rotate_deg), _vector(scale), ground,
                               _MaterialRef(material) if material is not None else None)
        return replace(self, _roots=self._roots + (placement,))

    def add_animation(self, target_node: str, name: str, channel: Literal["translation", "rotation", "scale"],
                      keyframes: Sequence[tuple[float, Sequence[float]]]) -> Assembly:
        """Add a named clip track. Rotation samples are XYZW quaternions."""
        timestamps = [time for time, _ in keyframes]
        values = [_vector(value, 4 if channel == "rotation" else 3) for _, value in keyframes]
        track = json.dumps({"clip": name, "target": target_node, "timestamps": timestamps, "values": {channel: values},
                            "interpolation": "slerp" if channel == "rotation" else "linear"}, allow_nan=False)
        return replace(self, _animations=self._animations + (track,))

    def _recipe_json(self, budget: ModelBudget | None = None) -> str:
        encoder = _RecipeEncoder(budget, len(self._roots))
        roots = [placement.encode(encoder) for placement in self._roots]
        encoded = json.dumps({
            "schema_version": 1,
            "name": self.name,
            "defs": encoder.defs,
            "materials": {name: asdict(value) for name, value in encoder.materials.items()},
            "roots": roots,
            "animations": [json.loads(track) for track in self._animations],
        }, allow_nan=False, ensure_ascii=True)
        # ASCII JSON has one UTF-8 byte per character, including escaped names.
        encoder.check_budget(recipe_bytes=len(encoded))
        return encoded

    def to_recipe_json(self) -> str:
        return _native.canonicalize_recipe_json(self._recipe_json())[0]

    def digest(self) -> str:
        return _native.canonicalize_recipe_json(self._recipe_json())[1]

    def compile(
        self, *, budget: ModelBudget | None = None, engine: Literal["auto", "exact", "robust"] = "auto",
        validate_f32_precision: bool = False, smooth_angle_deg: float = 45.0,
        check_coarse_overlap: bool = False, assets: dict[str, Scene] | None = None,
        cancellation: CancellationToken | None = None,
    ) -> CompiledModel:
        if cancellation is not None and cancellation.is_cancelled:
            # Native code constructs the structured cancellation error before parsing.
            return _native.compile_recipe_json("", cancellation=cancellation)
        return _native.compile_recipe_json(
            self._recipe_json(budget), budget=budget, engine=engine,
            validate_f32_precision=validate_f32_precision, smooth_angle_deg=smooth_angle_deg,
            check_coarse_overlap=check_coarse_overlap, assets=assets, cancellation=cancellation,
        )


class _RecipeEncoder:
    """Deterministic postorder names and structural sharing for each serialization."""

    def __init__(self, budget: ModelBudget | None, roots: int) -> None:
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
            name = "material_" + hashlib.sha256(json.dumps(asdict(ref.value), sort_keys=True).encode()).hexdigest()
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
            key = json.dumps(fields, sort_keys=True, allow_nan=False)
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

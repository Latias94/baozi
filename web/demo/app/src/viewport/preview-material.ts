import {
  ColorKeyframeTrack,
  Interpolant,
  InterpolateDiscrete,
  InterpolateLinear,
  NumberKeyframeTrack,
  Object3D,
  type BufferAttribute,
  type InterleavedBufferAttribute,
  type Material,
} from "three";

export type Accessor = BufferAttribute | InterleavedBufferAttribute;
type MaterialTarget = Object3D & { material: Material };
type Track = ColorKeyframeTrack | NumberKeyframeTrack;
const MATERIAL_POINTER = /^\/materials\/(\d+)(\/.+)$/;
const MATERIAL_PROPERTIES: Record<string, ReadonlyArray<readonly [string, number, number]>> = {
  "/pbrMetallicRoughness/baseColorFactor": [["color", 0, 3], ["opacity", 3, 1]],
  "/emissiveFactor": [["emissive", 0, 3]],
  "/pbrMetallicRoughness/metallicFactor": [["metalness", 0, 1]],
  "/pbrMetallicRoughness/roughnessFactor": [["roughness", 0, 1]],
};

export class PreviewMaterials {
  private readonly scene: Object3D;
  private readonly targets = new Map<Material, MaterialTarget>();
  private readonly groups = new Map<number, Set<Material>>();

  constructor(scene: Object3D, materialIndex: (material: Material) => number | undefined) {
    this.scene = scene;
    scene.traverse((object) => {
      const materials = (object as { material?: Material | Material[] }).material;
      if (!materials) return;
      for (const material of Array.isArray(materials) ? materials : [materials]) {
        const index = materialIndex(material);
        if (index === undefined) continue;
        let group = this.groups.get(index);
        if (!group) this.groups.set(index, group = new Set());
        group.add(material);
      }
    });
  }

  tracks(pointer: string, times: number[], output: Accessor, interpolation: string): Track[] {
    const match = MATERIAL_POINTER.exec(pointer);
    const properties = match && MATERIAL_PROPERTIES[match[2]];
    const materials = match && this.groups.get(Number(match[1]));
    if (!properties || !materials) return [];

    const cubic = interpolation === "CUBICSPLINE";
    const stride = properties.reduce((sum, [, , size]) => sum + size, 0);
    if (output.itemSize !== stride || output.count !== times.length * (cubic ? 3 : 1)) return [];
    if (!cubic && interpolation !== "STEP" && interpolation !== "LINEAR") return [];

    return properties.flatMap(([property, start, size]) => {
      const values = Array.from({ length: output.count * size }, (_, index) =>
        output.getComponent(Math.floor(index / size), start + index % size),
      );
      return [...materials].flatMap((material) => {
        if (!(property in material)) return [];
        const TrackType = size === 1 ? NumberKeyframeTrack : ColorKeyframeTrack;
        const track = new TrackType(
          `${this.target(material).uuid}.material.${property}`,
          times,
          values,
          interpolation === "STEP" ? InterpolateDiscrete : InterpolateLinear,
        );
        if (cubic) {
          track.createInterpolant = (result?: Float32Array) => new GltfSpline(track.times, track.values, size, result);
        }
        return [track];
      });
    });
  }

  private target(material: Material): MaterialTarget {
    let target = this.targets.get(material);
    if (!target) {
      target = Object.assign(new Object3D(), { material });
      this.targets.set(material, target);
      this.scene.add(target);
    }
    return target;
  }
}

class GltfSpline extends Interpolant {
  copySampleValue_(index: number): Float32Array {
    const offset = (index * 3 + 1) * this.valueSize;
    this.resultBuffer.set(this.sampleValues.subarray(offset, offset + this.valueSize));
    return this.resultBuffer;
  }

  interpolate_(right: number, start: number, time: number, end: number): Float32Array {
    const interval = end - start;
    const ratio = (time - start) / interval;
    const squared = ratio * ratio;
    const cubed = squared * ratio;
    const size = this.valueSize;
    const left = (right * 3 - 2) * size;
    const next = (right * 3 + 1) * size;
    const values = this.sampleValues;
    for (let lane = 0; lane < size; lane++) {
      this.resultBuffer[lane] =
        (2 * cubed - 3 * squared + 1) * values[left + lane] +
        (cubed - 2 * squared + ratio) * interval * values[left + size + lane] +
        (-2 * cubed + 3 * squared) * values[next + lane] +
        (cubed - squared) * interval * values[next - size + lane];
    }
    return this.resultBuffer;
  }
}

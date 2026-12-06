import * as THREE from "three";

export function disposeModel(
  root: THREE.Object3D,
  originalMaterials: ReadonlyMap<THREE.Mesh, THREE.Material | THREE.Material[]>,
): void {
  const geometries = new Set<THREE.BufferGeometry>();
  const materials = new Set<THREE.Material>();
  const textures = new Set<THREE.Texture>();
  root.traverse((obj) => {
    if (!(obj instanceof THREE.Mesh)) return;
    geometries.add(obj.geometry);
    const original = originalMaterials.get(obj) ?? obj.material;
    for (const material of Array.isArray(original) ? original : [original]) materials.add(material);
  });
  for (const geometry of geometries) geometry.dispose();
  for (const material of materials) {
    for (const value of Object.values(material)) {
      if (value instanceof THREE.Texture) textures.add(value);
    }
    material.dispose();
  }
  for (const texture of textures) texture.dispose();
}

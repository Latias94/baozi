import { Box3, InstancedMesh, Mesh, SkinnedMesh, type Object3D } from "three";

export function visibleMeshBounds(root: Object3D | undefined): Box3 | null {
  if (!root) return null;
  root.updateMatrixWorld(true);
  const bounds = new Box3();
  const worldBounds = new Box3();
  root.traverseVisible((object) => {
    if (!(object instanceof Mesh)) return;
    let box: Box3 | null;
    if (object instanceof InstancedMesh || object instanceof SkinnedMesh) {
      object.computeBoundingBox();
      box = object.boundingBox;
    } else {
      if (!object.geometry.boundingBox) object.geometry.computeBoundingBox();
      box = object.geometry.boundingBox;
    }
    if (box && !box.isEmpty()) bounds.union(worldBounds.copy(box).applyMatrix4(object.matrixWorld));
  });
  return bounds.isEmpty() ? null : bounds;
}

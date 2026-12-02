import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { BooleanKeyframeTrack, BoxGeometry, Group, InterpolateDiscrete, Mesh } from "three";
import { PreviewAnimation } from "../src/viewport/preview-animation.ts";
import { visibleMeshBounds } from "../src/viewport/preview-bounds.ts";
import { createPreviewLoader, previewVisibility, unsupportedPointerTracks } from "../src/viewport/preview-gltf.ts";

function seedGlb(edit = () => {}) {
  const document = JSON.parse(readFileSync(
    new URL("../../../../fuzz/corpus/gltf_import/node_visibility.gltf", import.meta.url),
    "utf8",
  ));
  let binary = Buffer.from(document.buffers[0].uri.split(",")[1], "base64");
  delete document.buffers[0].uri;
  edit(document, (values, type, size = 1) => {
    const byteOffset = Math.ceil(binary.length / 4) * 4;
    const data = Buffer.alloc(values.length * 4);
    values.forEach((value, index) => data.writeFloatLE(value, index * 4));
    binary = Buffer.concat([binary, Buffer.alloc(byteOffset - binary.length), data]);
    const bufferView = document.bufferViews.length;
    document.bufferViews.push({ buffer: 0, byteOffset, byteLength: data.length });
    const accessor = document.accessors.length;
    document.accessors.push({ bufferView, componentType: 5126, count: values.length / size, type });
    return accessor;
  });
  document.buffers[0].byteLength = binary.length;

  const json = Buffer.from(JSON.stringify(document));
  const jsonLength = Math.ceil(json.length / 4) * 4;
  const binaryLength = Math.ceil(binary.length / 4) * 4;
  const glb = Buffer.alloc(28 + jsonLength + binaryLength);
  glb.write("glTF", 0);
  glb.writeUInt32LE(2, 4);
  glb.writeUInt32LE(glb.length, 8);
  glb.writeUInt32LE(jsonLength, 12);
  glb.write("JSON", 16);
  glb.fill(0x20, 20, 20 + jsonLength);
  json.copy(glb, 20);
  glb.writeUInt32LE(binaryLength, 20 + jsonLength);
  glb.write("BIN\0", 24 + jsonLength);
  binary.copy(glb, 28 + jsonLength);
  return glb.buffer;
}

test("preview playback and scrubbing both sample the final visibility key", async () => {
  const { scene, animations } = await createPreviewLoader().parseAsync(seedGlb(), "");
  const [parent] = scene.children;
  const [child] = parent.children;
  const [clip] = animations;
  const [track] = clip.tracks;
  assert.equal(parent.visible, false);
  assert.equal(child.visible, true);
  assert.equal(clip.duration, 1);
  assert.ok(track instanceof BooleanKeyframeTrack);
  assert.equal(track.getInterpolation(), InterpolateDiscrete);
  assert.deepEqual(track.values, [false, true]);

  const animation = new PreviewAnimation(scene);
  animation.select(clip);
  assert.deepEqual(JSON.parse(previewVisibility(scene)), [[0, false]]);
  animation.advance(0.75);
  assert.equal(parent.visible, false);
  animation.advance(0.375);
  assert.equal(animation.time, 1);
  assert.equal(parent.visible, true);
  animation.advance(0.125);
  assert.equal(animation.time, 0.25);
  assert.equal(parent.visible, false);

  animation.seek(1 - Number.EPSILON);
  assert.equal(parent.visible, false);
  animation.seek(1);
  assert.equal(parent.visible, true);
  assert.deepEqual(JSON.parse(previewVisibility(scene)), [[0, true]]);
  assert.equal(child.parent, parent);
  animation.seek(0);
  assert.equal(parent.visible, false);
});

test("visibility animation preserves hierarchy, lights, and authored state on clip switch", async () => {
  const glb = seedGlb((document) => {
    const hidden = { KHR_node_visibility: { visible: false } };
    document.extensionsUsed.push("KHR_lights_punctual");
    document.extensions = { KHR_lights_punctual: { lights: [{ type: "point" }] } };
    document.nodes[1].extensions = { KHR_lights_punctual: { light: 0 } };
    document.nodes[0].children.push(document.nodes.length);
    document.nodes.push({ mesh: 0, extensions: hidden });
    const translation = document.accessors.length;
    document.accessors.push({ componentType: 5126, count: 2, type: "VEC3" });
    document.animations.push({
      name: "No visibility channels",
      channels: [{ sampler: 0, target: { node: 0, path: "translation" } }],
      samplers: [{ input: 1, output: translation }],
    });
  });
  const { scene, animations } = await createPreviewLoader().parseAsync(glb, "");
  const [parent] = scene.children;
  const [litChild, hiddenChild] = parent.children;
  const animation = new PreviewAnimation(scene);
  const visibleAttachments = () => {
    const objects = [];
    scene.traverseVisible((object) => {
      if (object.isLight || object.isPoints) objects.push(object);
    });
    return objects;
  };

  assert.equal(hiddenChild.visible, false);
  assert.deepEqual(visibleAttachments(), []);
  animation.select(animations[0]);
  animation.seek(1);
  assert.equal(litChild.parent, parent);
  assert.equal(hiddenChild.parent, parent);
  assert.deepEqual(visibleAttachments().map(({ type }) => type).sort(), ["PointLight", "Points"]);

  animation.select(animations[1]);
  assert.equal(parent.visible, false);
  assert.deepEqual(visibleAttachments(), []);
});

test("a mixed clip previews material factors for its full duration", async () => {
  const glb = seedGlb((document, accessor) => {
    document.meshes[0].primitives[0].mode = 4;
    document.meshes[0].primitives[0].material = 0;
    document.accessors[0].count = 3;
    document.materials = [{ alphaMode: "BLEND", emissiveFactor: [0.25, 0.25, 0.25] }];
    const input = accessor([0, 4], "SCALAR");
    const animation = document.animations[0];
    const addTrack = (pointer, output, interpolation) => {
      const sampler = animation.samplers.length;
      animation.samplers.push({ input, output, interpolation });
      animation.channels.push({
        sampler,
        target: { path: "pointer", extensions: { KHR_animation_pointer: { pointer } } },
      });
    };
    const pbr = "/materials/0/pbrMetallicRoughness";
    addTrack(`${pbr}/baseColorFactor`, accessor([1, 0, 0, 1, 0, 0, 1, 0.5], "VEC4", 4));
    addTrack("/materials/0/emissiveFactor", accessor([0, 0, 0, 0, 1, 0], "VEC3", 3));
    addTrack(`${pbr}/metallicFactor`, accessor([0, 0.5], "SCALAR"), "STEP");
    addTrack(`${pbr}/roughnessFactor`, accessor([0, 0, 0, 0, 1, 0], "SCALAR"), "CUBICSPLINE");
  });
  const { scene, animations } = await createPreviewLoader().parseAsync(glb, "");
  const [parent] = scene.children;
  const [{ material }] = parent.children;
  const [clip] = animations;
  const animation = new PreviewAnimation(scene);
  assert.equal(clip.duration, 4);
  assert.equal(unsupportedPointerTracks(clip), 0);
  animation.select(clip);
  animation.advance(0.75);
  assert.equal(parent.visible, false);
  animation.advance(0.25);
  assert.equal(parent.visible, true);
  assert.deepEqual(material.color.toArray(), [0.75, 0, 0.25]);
  assert.equal(material.roughness, 0.15625);
  animation.seek(2);
  assert.equal(parent.visible, true);
  assert.deepEqual(material.color.toArray(), [0.5, 0, 0.5]);
  assert.deepEqual(material.emissive.toArray(), [0, 0.5, 0]);
  assert.equal(material.opacity, 0.75);
  assert.equal(material.metalness, 0);
  animation.seek(4);
  assert.equal(material.metalness, 0.5);
  animation.stop();
  assert.deepEqual(material.emissive.toArray(), [0.25, 0.25, 0.25]);
});

test("unbound pointer tracks still set the clip duration", async () => {
  const glb = seedGlb((document, accessor) => {
    document.animations[0].channels.push({
      sampler: 1,
      target: { path: "pointer", extensions: { KHR_animation_pointer: { pointer: "/materials/0/alphaCutoff" } } },
    });
    document.animations[0].samplers.push({
      input: accessor([0, 6], "SCALAR"),
      output: accessor([0, 1], "SCALAR"),
    });
  });
  const { animations: [clip] } = await createPreviewLoader().parseAsync(glb, "");
  assert.equal(clip.duration, 6);
  assert.equal(unsupportedPointerTracks(clip), 1);
});

test("stage and Fit bounds exclude hidden descendants, even after their parent is revealed", async () => {
  const { scene, animations: [clip] } = await createPreviewLoader().parseAsync(seedGlb(), "");
  const [parent] = scene.children;
  const near = new Mesh(new BoxGeometry(2, 2, 2));
  parent.add(near);
  const hidden = new Group();
  hidden.visible = false;
  const distant = new Mesh(near.geometry);
  distant.position.x = 10_000;
  hidden.add(distant);
  parent.add(hidden);

  const animation = new PreviewAnimation(scene);
  animation.select(clip);
  assert.equal(visibleMeshBounds(scene), null);
  animation.seek(1);
  assert.deepEqual(visibleMeshBounds(scene).max.toArray(), [1, 1, 1]);
  hidden.visible = true;
  assert.deepEqual(visibleMeshBounds(scene).max.toArray(), [10_001, 1, 1]);
});

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { BooleanKeyframeTrack, InterpolateDiscrete } from "three";
import { PreviewAnimation } from "../src/viewport/preview-animation.ts";
import { createPreviewLoader } from "../src/viewport/preview-gltf.ts";

function seedGlb(edit = () => {}) {
  const document = JSON.parse(readFileSync(
    new URL("../../../../fuzz/corpus/gltf_import/node_visibility.gltf", import.meta.url),
    "utf8",
  ));
  const binary = Buffer.from(document.buffers[0].uri.split(",")[1], "base64");
  delete document.buffers[0].uri;
  edit(document);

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

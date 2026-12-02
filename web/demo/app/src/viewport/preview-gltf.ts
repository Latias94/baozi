import {
  BooleanKeyframeTrack,
  type AnimationClip,
  type Object3D,
} from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { PreviewMaterials, type Accessor } from "./preview-material.ts";

const NODE_VISIBILITY = "KHR_node_visibility";
const VISIBILITY_POINTER = /^\/nodes\/(\d+)\/extensions\/KHR_node_visibility\/visible$/;

const unsupportedPointers = new WeakMap<AnimationClip, number>();
const animatedVisibilityNodes = new WeakMap<Object3D, Map<number, Object3D>>();

interface PreviewDocument {
  nodes?: Array<{ extensions?: { KHR_node_visibility?: { visible?: boolean } } }>;
  animations?: Array<{
    extras?: { baoziPreviewDuration?: number; baoziPreviewOmittedPointerTracks?: number };
    channels: Array<{
      sampler: number;
      target: { path: string; extensions?: { KHR_animation_pointer?: { pointer: string } } };
    }>;
    samplers: Array<{ input: number; output: number; interpolation?: string }>;
  }>;
}

export function unsupportedPointerTracks(clip: AnimationClip): number {
  return unsupportedPointers.get(clip) ?? 0;
}

export function previewVisibility(scene: Object3D | undefined): string {
  const nodes = scene && animatedVisibilityNodes.get(scene);
  if (!nodes) return "[]";
  return JSON.stringify(Array.from(nodes, ([index, target]) => {
    let visible = true;
    for (let node: Object3D | null = target; node && node !== scene; node = node.parent) {
      if (!node.visible) {
        visible = false;
        break;
      }
    }
    return [index, visible];
  }));
}

export function createPreviewLoader(): GLTFLoader {
  return new GLTFLoader().register((parser) => ({
    name: NODE_VISIBILITY,
    async afterRoot({ scene, animations }) {
      const { nodes = [], animations: definitions = [] }: PreviewDocument = parser.json;
      await Promise.all(nodes.map(async (definition, index) => {
        const visible = definition.extensions?.[NODE_VISIBILITY]?.visible;
        if (visible !== undefined) {
          const node: Object3D = await parser.getDependency("node", index);
          node.visible = visible;
        }
      }));

      const visibilityNodes = new Map<number, Object3D>();
      const materials = new PreviewMaterials(scene, (material) => parser.associations.get(material)?.materials);
      await Promise.all(definitions.map(async ({ channels, samplers, extras }, index) => {
        const clip = animations[index];
        const results = await Promise.all(channels.map(async ({ sampler, target }) => {
          if (target.path !== "pointer") return null;
          const pointer = target.extensions?.KHR_animation_pointer?.pointer;
          const { input, output, interpolation = "LINEAR" } = samplers[sampler];
          const times: Accessor = await parser.getDependency("accessor", input);
          const end = times.count ? times.getX(times.count - 1) : 0;
          if (!pointer || !times.count) return { end, tracks: [] };

          const keys = Array.from({ length: times.count }, (_, key) => times.getX(key));
          const values: Accessor = await parser.getDependency("accessor", output);
          const match = VISIBILITY_POINTER.exec(pointer);
          if (!match) return { end, tracks: materials.tracks(pointer, keys, values, interpolation) };
          if (interpolation !== "STEP" || values.count !== times.count) return { end, tracks: [] };

          const nodeIndex = Number(match[1]);
          const node: Object3D = await parser.getDependency("node", nodeIndex);
          visibilityNodes.set(nodeIndex, node);
          return { end, tracks: [new BooleanKeyframeTrack(
            `${node.uuid}.visible`, keys,
            Array.from({ length: values.count }, (_, key) => values.getX(key) !== 0),
          )] };
        }));
        let unbound = extras?.baoziPreviewOmittedPointerTracks ?? 0;
        clip.duration = Math.max(clip.duration, extras?.baoziPreviewDuration ?? 0);
        for (const result of results) {
          if (!result) continue;
          clip.duration = Math.max(clip.duration, result.end);
          if (result.tracks.length === 0) unbound++;
          clip.tracks.push(...result.tracks);
        }
        unsupportedPointers.set(clip, unbound);
      }));
      animatedVisibilityNodes.set(scene, visibilityNodes);
    },
  }));
}

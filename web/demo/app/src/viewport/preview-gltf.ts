import {
  BooleanKeyframeTrack,
  type BufferAttribute,
  type InterleavedBufferAttribute,
  type Object3D,
} from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";

const NODE_VISIBILITY = "KHR_node_visibility";
const VISIBILITY_POINTER = /^\/nodes\/(\d+)\/extensions\/KHR_node_visibility\/visible$/;

type Accessor = BufferAttribute | InterleavedBufferAttribute;

interface PreviewDocument {
  nodes?: Array<{ extensions?: { KHR_node_visibility?: { visible?: boolean } } }>;
  animations?: Array<{
    channels: Array<{
      sampler: number;
      target: { path: string; extensions?: { KHR_animation_pointer?: { pointer: string } } };
    }>;
    samplers: Array<{ input: number; output: number; interpolation?: string }>;
  }>;
}

export function createPreviewLoader(): GLTFLoader {
  return new GLTFLoader().register((parser) => ({
    name: NODE_VISIBILITY,
    async afterRoot({ animations }) {
      const { nodes = [], animations: definitions = [] }: PreviewDocument = parser.json;
      await Promise.all(nodes.map(async (definition, index) => {
        const visible = definition.extensions?.[NODE_VISIBILITY]?.visible;
        if (visible !== undefined) {
          const node: Object3D = await parser.getDependency("node", index);
          node.visible = visible;
        }
      }));

      await Promise.all(definitions.map(async ({ channels, samplers }, index) => {
        const tracks = await Promise.all(channels.map(async ({ sampler, target }) => {
          const pointer = target.extensions?.KHR_animation_pointer?.pointer;
          const match = target.path === "pointer" && pointer && VISIBILITY_POINTER.exec(pointer);
          const { input, output, interpolation } = samplers[sampler];
          if (!match || interpolation !== "STEP") return null;

          const [node, times, values]: [Object3D, Accessor, Accessor] = await Promise.all([
            parser.getDependency("node", Number(match[1])),
            parser.getDependency("accessor", input),
            parser.getDependency("accessor", output),
          ]);
          return new BooleanKeyframeTrack(
            `${node.uuid}.visible`,
            Array.from({ length: times.count }, (_, key) => times.getX(key)),
            Array.from({ length: values.count }, (_, key) => values.getX(key) !== 0),
          );
        }));
        const visibilityTracks = tracks.filter((track) => track !== null);
        if (visibilityTracks.length > 0) {
          const clip = animations[index];
          clip.tracks = clip.tracks.concat(visibilityTracks);
          clip.resetDuration();
        }
      }));
    },
  }));
}

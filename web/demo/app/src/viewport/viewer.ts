import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import type { ShadingMode } from "../types";

export interface MorphHandle {
  name: string;
  mesh: THREE.Mesh;
  index: number;
  weight: number;
}

export interface ViewportAnimationState {
  clips: Array<{ name: string; duration: number }>;
  morphs: MorphHandle[];
}

export class StudioViewport {
  private renderer: THREE.WebGLRenderer;
  private scene: THREE.Scene;
  private camera: THREE.PerspectiveCamera;
  private controls: OrbitControls;
  private loader = new GLTFLoader();
  private grid: THREE.GridHelper;
  private boxHelper: THREE.Box3Helper | null = null;
  private showBounds = false;

  private modelRoot: THREE.Group | null = null;
  private meshletMesh: THREE.Mesh | null = null;
  private originalMaterials = new Map<THREE.Mesh, THREE.Material | THREE.Material[]>();
  private shadingMode: ShadingMode = "pbr";

  private normalMaterial: THREE.MeshNormalMaterial;
  private uvCheckerMaterial: THREE.MeshStandardMaterial;
  private uvTexture: THREE.CanvasTexture;
  private meshletMaterial: THREE.MeshStandardMaterial;

  private mixer: THREE.AnimationMixer | null = null;
  private clips: THREE.AnimationClip[] = [];
  private activeAction: THREE.AnimationAction | null = null;
  private isPlaying = true;
  private morphHandles: MorphHandle[] = [];

  private clock = new THREE.Clock();
  private resizeObserver: ResizeObserver;
  private animFrameId = 0;
  private onAnimTick?: (time: number, duration: number) => void;

  constructor(private canvas: HTMLCanvasElement, onAnimTick?: (time: number, duration: number) => void) {
    this.onAnimTick = onAnimTick;
    this.renderer = new THREE.WebGLRenderer({
      canvas,
      antialias: true,
      alpha: false,
      powerPreference: "high-performance",
    });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.outputColorSpace = THREE.SRGBColorSpace;
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping;
    this.renderer.toneMappingExposure = 1.22;

    this.scene = new THREE.Scene();
    this.scene.background = new THREE.Color(0x0f141c);

    const pmrem = new THREE.PMREMGenerator(this.renderer);
    const envTex = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
    this.scene.environment = envTex;
    pmrem.dispose();

    const key = new THREE.DirectionalLight(0xfff6e8, 1.85);
    key.position.set(4, 7, 5);
    this.scene.add(key);

    const rim = new THREE.DirectionalLight(0x9ce2f2, 0.75);
    rim.position.set(-5, 3, -5);
    this.scene.add(rim);

    const hemi = new THREE.HemisphereLight(0xe4edf9, 0x222936, 0.65);
    this.scene.add(hemi);

    this.grid = new THREE.GridHelper(10, 20, 0x334155, 0x1b2330);
    this.scene.add(this.grid);

    const rect = canvas.parentElement?.getBoundingClientRect();
    const w = Math.max(1, rect?.width || 800);
    const h = Math.max(1, rect?.height || 600);
    this.camera = new THREE.PerspectiveCamera(45, w / h, 0.01, 2000);
    this.camera.position.set(2.4, 1.8, 3.0);
    this.renderer.setSize(w, h, false);

    this.controls = new OrbitControls(this.camera, canvas);
    this.controls.enableDamping = true;
    this.controls.dampingFactor = 0.07;
    this.controls.target.set(0, 0.3, 0);
    this.controls.update();

    this.normalMaterial = new THREE.MeshNormalMaterial({ side: THREE.DoubleSide });
    this.uvTexture = createUvCheckerTexture();
    this.uvCheckerMaterial = new THREE.MeshStandardMaterial({
      map: this.uvTexture,
      roughness: 0.65,
      metalness: 0.05,
      side: THREE.DoubleSide,
    });
    this.meshletMaterial = new THREE.MeshStandardMaterial({
      vertexColors: true,
      roughness: 0.58,
      metalness: 0.08,
      flatShading: true,
      side: THREE.DoubleSide,
    });

    this.resizeObserver = new ResizeObserver(() => this.resize());
    if (canvas.parentElement) {
      this.resizeObserver.observe(canvas.parentElement);
    }
    this.loop();
  }

  private resize(): void {
    const parent = this.canvas.parentElement;
    if (!parent) return;
    const w = Math.max(1, parent.clientWidth);
    const h = Math.max(1, parent.clientHeight);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    this.renderer.setSize(w, h, false);
  }

  private loop = (): void => {
    this.animFrameId = requestAnimationFrame(this.loop);
    const dt = Math.min(this.clock.getDelta(), 0.1);
    if (this.mixer && this.isPlaying) {
      this.mixer.update(dt);
    }
    if (this.activeAction && this.onAnimTick) {
      const clip = this.activeAction.getClip();
      this.onAnimTick(this.activeAction.time, clip.duration);
    }
    this.controls.update();
    this.renderer.render(this.scene, this.camera);
  };

  public async loadPreviewGlb(glbBuffer: ArrayBuffer, preserveCamera = false): Promise<ViewportAnimationState> {
    const parsed = await this.loader.parseAsync(glbBuffer, "");
    this.clearCurrentModel();

    const root = new THREE.Group();
    root.add(parsed.scene);
    this.scene.add(root);
    this.modelRoot = root;

    this.originalMaterials.clear();
    this.morphHandles = [];

    root.traverse((obj) => {
      if (obj instanceof THREE.Mesh) {
        this.originalMaterials.set(obj, obj.material);
        // Ensure vertex-colored PLY meshes display colors brightly even with default glTF PBR.
        if (obj.geometry.getAttribute("color")) {
          const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
          for (const mat of mats) {
            if ("vertexColors" in mat) {
              (mat as THREE.MeshStandardMaterial).vertexColors = true;
              mat.needsUpdate = true;
            }
          }
        }
        if (obj.morphTargetInfluences && obj.morphTargetInfluences.length > 0) {
          const dict = obj.morphTargetDictionary ?? {};
          const reverse = new Map<number, string>();
          for (const [k, idx] of Object.entries(dict)) {
            reverse.set(idx, k);
          }
          obj.morphTargetInfluences.forEach((weight, idx) => {
            this.morphHandles.push({
              name: reverse.get(idx) ?? `Target #${idx}`,
              mesh: obj,
              index: idx,
              weight,
            });
          });
        }
      }
    });

    this.clips = parsed.animations || [];
    if (this.clips.length > 0) {
      this.mixer = new THREE.AnimationMixer(parsed.scene);
      this.selectClip(0);
      this.isPlaying = true;
    } else {
      this.mixer = null;
      this.activeAction = null;
    }

    this.rebuildBoundsAndGrid();
    if (!preserveCamera) {
      this.resetCamera();
    }

    if (this.shadingMode !== "meshlets") {
      this.applyShadingToModel(this.shadingMode);
    }

    return {
      clips: this.clips.map((c, idx) => ({
        name: c.name || `Clip #${idx}`,
        duration: c.duration,
      })),
      morphs: this.morphHandles,
    };
  }

  public setMeshletOverlay(positions: Float32Array, normals: Float32Array, colors: Float32Array): void {
    this.clearMeshletMesh();
    const geom = new THREE.BufferGeometry();
    geom.setAttribute("position", new THREE.BufferAttribute(positions, 3));
    geom.setAttribute("normal", new THREE.BufferAttribute(normals, 3));
    geom.setAttribute("color", new THREE.BufferAttribute(colors, 3));
    geom.computeBoundingSphere();

    const mesh = new THREE.Mesh(geom, this.meshletMaterial);
    this.scene.add(mesh);
    this.meshletMesh = mesh;
    if (this.modelRoot) {
      this.modelRoot.visible = false;
    }
    this.shadingMode = "meshlets";
  }

  public setShadingMode(mode: ShadingMode): void {
    this.shadingMode = mode;
    if (mode === "meshlets") {
      if (this.modelRoot) this.modelRoot.visible = false;
      if (this.meshletMesh) this.meshletMesh.visible = true;
      return;
    }
    if (this.meshletMesh) this.meshletMesh.visible = false;
    if (this.modelRoot) {
      this.modelRoot.visible = true;
      this.applyShadingToModel(mode);
    }
  }

  private applyShadingToModel(mode: ShadingMode): void {
    for (const [mesh, orig] of this.originalMaterials.entries()) {
      if (mode === "pbr") {
        mesh.material = orig;
        setWireframe(orig, false);
      } else if (mode === "wireframe") {
        mesh.material = orig;
        setWireframe(orig, true);
      } else if (mode === "normals") {
        mesh.material = this.normalMaterial;
      } else if (mode === "uv") {
        mesh.material = this.uvCheckerMaterial;
      }
    }
  }

  public setGridVisible(visible: boolean): void {
    this.grid.visible = visible;
  }

  public setBoundsVisible(visible: boolean): void {
    this.showBounds = visible;
    if (this.boxHelper) {
      this.boxHelper.visible = visible;
    }
  }

  public selectClip(index: number): void {
    if (!this.mixer || index < 0 || index >= this.clips.length) return;
    if (this.activeAction) {
      this.activeAction.stop();
    }
    const action = this.mixer.clipAction(this.clips[index]);
    action.reset();
    action.play();
    this.activeAction = action;
  }

  public setPlaying(playing: boolean): void {
    this.isPlaying = playing;
  }

  public scrubTo(seconds: number): void {
    if (!this.mixer || !this.activeAction) return;
    this.activeAction.time = Math.max(0, seconds);
    this.mixer.update(0);
  }

  public setMorphWeight(index: number, weight: number): void {
    const handle = this.morphHandles[index];
    if (!handle || !handle.mesh.morphTargetInfluences) return;
    handle.weight = weight;
    handle.mesh.morphTargetInfluences[handle.index] = weight;
  }

  public resetCamera(): void {
    const box = this.computeModelBox();
    if (!box || box.isEmpty()) {
      this.camera.position.set(2.4, 1.8, 3.0);
      this.controls.target.set(0, 0.3, 0);
      this.controls.update();
      return;
    }
    const center = box.getCenter(new THREE.Vector3());
    const size = box.getSize(new THREE.Vector3());
    const radius = Math.max(size.length() * 0.5, 0.1);
    const fovRad = THREE.MathUtils.degToRad(this.camera.fov);
    const dist = (radius / Math.sin(fovRad * 0.5)) * 1.15;

    this.camera.near = Math.max(radius * 0.002, 0.001);
    this.camera.far = Math.max(radius * 60, 100);
    this.camera.updateProjectionMatrix();

    const dir = new THREE.Vector3(0.72, 0.48, 0.85).normalize();
    this.camera.position.copy(center).addScaledVector(dir, dist);
    this.controls.target.copy(center);
    this.controls.minDistance = radius * 0.15;
    this.controls.maxDistance = radius * 16;
    this.controls.update();
  }

  private computeModelBox(): THREE.Box3 | null {
    if (!this.modelRoot) return null;
    this.modelRoot.updateMatrixWorld(true);
    const box = new THREE.Box3().setFromObject(this.modelRoot);
    return box.isEmpty() ? null : box;
  }

  private rebuildBoundsAndGrid(): void {
    if (this.boxHelper) {
      this.scene.remove(this.boxHelper);
      this.boxHelper.dispose();
      this.boxHelper = null;
    }
    const box = this.computeModelBox();
    if (!box) return;
    const size = box.getSize(new THREE.Vector3());
    const maxDim = Math.max(size.x, size.y, size.z, 0.5);
    const gridScale = Math.pow(2, Math.round(Math.log2(Math.max(maxDim * 2.5, 2))));
    this.grid.scale.setScalar(gridScale / 10);
    this.grid.position.y = box.min.y;

    this.boxHelper = new THREE.Box3Helper(box, 0xf0a848);
    this.boxHelper.visible = this.showBounds;
    this.scene.add(this.boxHelper);
  }

  private clearMeshletMesh(): void {
    if (!this.meshletMesh) return;
    this.scene.remove(this.meshletMesh);
    this.meshletMesh.geometry.dispose();
    this.meshletMesh = null;
  }

  private clearCurrentModel(): void {
    this.clearMeshletMesh();
    if (this.mixer) {
      this.mixer.stopAllAction();
      this.mixer = null;
    }
    this.activeAction = null;
    this.clips = [];
    this.morphHandles = [];

    if (!this.modelRoot) return;
    this.scene.remove(this.modelRoot);
    this.modelRoot.traverse((obj) => {
      if (obj instanceof THREE.Mesh) {
        obj.geometry.dispose();
        const orig = this.originalMaterials.get(obj) ?? obj.material;
        const mats = Array.isArray(orig) ? orig : [orig];
        for (const m of mats) {
          disposeMaterial(m);
        }
      }
    });
    this.originalMaterials.clear();
    this.modelRoot = null;
  }

  public dispose(): void {
    cancelAnimationFrame(this.animFrameId);
    this.resizeObserver.disconnect();
    this.clearCurrentModel();
    this.normalMaterial.dispose();
    this.uvCheckerMaterial.dispose();
    this.uvTexture.dispose();
    this.meshletMaterial.dispose();
    this.controls.dispose();
    this.renderer.dispose();
  }
}

function setWireframe(material: THREE.Material | THREE.Material[], enabled: boolean): void {
  const mats = Array.isArray(material) ? material : [material];
  for (const mat of mats) {
    if ("wireframe" in mat) {
      (mat as THREE.MeshStandardMaterial).wireframe = enabled;
    }
  }
}

function disposeMaterial(mat: THREE.Material): void {
  const rec = mat as unknown as Record<string, unknown>;
  for (const val of Object.values(rec)) {
    if (val instanceof THREE.Texture) {
      val.dispose();
    }
  }
  mat.dispose();
}

function createUvCheckerTexture(): THREE.CanvasTexture {
  const size = 256;
  const cells = 8;
  const cell = size / cells;
  const c = document.createElement("canvas");
  c.width = size;
  c.height = size;
  const ctx = c.getContext("2d")!;
  for (let y = 0; y < cells; y++) {
    for (let x = 0; x < cells; x++) {
      const even = (x + y) % 2 === 0;
      ctx.fillStyle = even ? "#e6ebf3" : "#253041";
      ctx.fillRect(x * cell, y * cell, cell, cell);
      if (x === 0 && y === 0) {
        ctx.fillStyle = "#f0a848";
        ctx.fillRect(4, 4, cell - 8, cell - 8);
      }
    }
  }
  const tex = new THREE.CanvasTexture(c);
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.colorSpace = THREE.SRGBColorSpace;
  return tex;
}

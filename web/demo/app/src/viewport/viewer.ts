import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { LightingPreset, ShadingMode } from "../types";
import { PreviewAnimation } from "./preview-animation";
import { visibleMeshBounds } from "./preview-bounds";
import { createPreviewLoader, previewVisibility, unsupportedPointerTracks } from "./preview-gltf";

export interface MorphHandle {
  name: string;
  mesh: THREE.Mesh;
  index: number;
  weight: number;
}

export interface ViewportAnimationState {
  clips: Array<{ name: string; duration: number; unsupportedPointerTracks: number }>;
  morphs: MorphHandle[];
}

interface StudioLightRig {
  keyColor: number;
  keyIntensity: number;
  rimColor: number;
  rimIntensity: number;
  hemiSky: number;
  hemiGround: number;
  hemiIntensity: number;
  exposure: number;
  shadowOpacity: number;
  gridCenter: number;
  gridLines: number;
}

const RIGS: Record<LightingPreset, StudioLightRig> = {
  dramatic: {
    keyColor: 0xfff3e0,
    keyIntensity: 2.3,
    rimColor: 0x6ce0ff,
    rimIntensity: 1.25,
    hemiSky: 0xc9dbf5,
    hemiGround: 0x161b24,
    hemiIntensity: 0.45,
    exposure: 1.22,
    shadowOpacity: 0.48,
    gridCenter: 0x334257,
    gridLines: 0x18202d,
  },
  studio: {
    keyColor: 0xffffff,
    keyIntensity: 2.1,
    rimColor: 0xbce6ff,
    rimIntensity: 0.9,
    hemiSky: 0xe6effa,
    hemiGround: 0x202735,
    hemiIntensity: 0.65,
    exposure: 1.18,
    shadowOpacity: 0.36,
    gridCenter: 0x3c4b62,
    gridLines: 0x1f2837,
  },
  warm: {
    keyColor: 0xffe9c7,
    keyIntensity: 2.25,
    rimColor: 0x99d0ec,
    rimIntensity: 0.72,
    hemiSky: 0xfaebd5,
    hemiGround: 0x261f1b,
    hemiIntensity: 0.62,
    exposure: 1.16,
    shadowOpacity: 0.4,
    gridCenter: 0x524538,
    gridLines: 0x28221d,
  },
  bright: {
    keyColor: 0xffffff,
    keyIntensity: 2.2,
    rimColor: 0xd4e6ff,
    rimIntensity: 0.65,
    hemiSky: 0xffffff,
    hemiGround: 0x9da8b8,
    hemiIntensity: 0.85,
    exposure: 1.06,
    shadowOpacity: 0.24,
    gridCenter: 0x8d9bb0,
    gridLines: 0xbcc6d4,
  },
};

export class StudioViewport {
  private renderer: THREE.WebGLRenderer;
  private scene: THREE.Scene;
  private camera: THREE.PerspectiveCamera;
  private controls: OrbitControls;
  private loader = createPreviewLoader();
  private pmrem: THREE.PMREMGenerator;
  private envTextures = new Map<LightingPreset, THREE.Texture>();
  private activePreset: LightingPreset = "dramatic";

  private keyLight: THREE.DirectionalLight;
  private rimLight: THREE.DirectionalLight;
  private hemiLight: THREE.HemisphereLight;
  private shadowPlane: THREE.Mesh;
  private shadowMat: THREE.ShadowMaterial;
  private grid: THREE.GridHelper;
  private boxHelper: THREE.Box3Helper | null = null;
  private showBounds = false;
  private showGrid = true;

  private modelRoot: THREE.Group | null = null;
  private meshletMesh: THREE.Mesh | null = null;
  private originalMaterials = new Map<THREE.Mesh, THREE.Material | THREE.Material[]>();
  private shadingMode: ShadingMode = "pbr";

  private normalMaterial: THREE.MeshNormalMaterial;
  private uvCheckerMaterial: THREE.MeshStandardMaterial;
  private uvTexture: THREE.CanvasTexture;
  private meshletMaterial: THREE.MeshStandardMaterial;

  private animation: PreviewAnimation | null = null;
  private clips: THREE.AnimationClip[] = [];
  private isPlaying = true;
  private morphHandles: MorphHandle[] = [];

  private clock = new THREE.Clock();
  private resizeObserver: ResizeObserver;
  private animFrameId = 0;
  private dirty = true;
  private onAnimTick?: (time: number, duration: number) => void;
  private onAutoRotateChange?: (enabled: boolean) => void;

  constructor(
    private canvas: HTMLCanvasElement,
    onAnimTick?: (time: number, duration: number) => void,
    onAutoRotateChange?: (enabled: boolean) => void,
  ) {
    this.onAnimTick = onAnimTick;
    this.onAutoRotateChange = onAutoRotateChange;

    this.renderer = new THREE.WebGLRenderer({
      canvas,
      antialias: true,
      alpha: true,
      powerPreference: "high-performance",
    });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.outputColorSpace = THREE.SRGBColorSpace;
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping;
    this.renderer.toneMappingExposure = 1.22;
    this.renderer.shadowMap.enabled = true;
    this.renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    this.renderer.shadowMap.autoUpdate = false;
    this.renderer.shadowMap.needsUpdate = true;
    this.renderer.setClearColor(0x000000, 0);

    this.scene = new THREE.Scene();
    this.pmrem = new THREE.PMREMGenerator(this.renderer);
    this.pmrem.compileEquirectangularShader();

    this.keyLight = new THREE.DirectionalLight(0xfff3e0, 2.3);
    this.keyLight.position.set(4, 7, 5);
    this.keyLight.castShadow = true;
    this.keyLight.shadow.mapSize.set(2048, 2048);
    this.keyLight.shadow.bias = -0.0004;
    this.keyLight.shadow.normalBias = 0.02;
    this.keyLight.shadow.radius = 4;
    this.scene.add(this.keyLight);
    this.scene.add(this.keyLight.target);

    this.rimLight = new THREE.DirectionalLight(0x6ce0ff, 1.25);
    this.rimLight.position.set(-5, 3, -5);
    this.scene.add(this.rimLight);

    this.hemiLight = new THREE.HemisphereLight(0xc9dbf5, 0x161b24, 0.45);
    this.scene.add(this.hemiLight);

    this.shadowMat = new THREE.ShadowMaterial({ opacity: 0.45, depthWrite: false });
    this.shadowPlane = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), this.shadowMat);
    this.shadowPlane.rotation.x = -Math.PI / 2;
    this.shadowPlane.receiveShadow = true;
    this.scene.add(this.shadowPlane);

    this.grid = this.createGrid(RIGS.dramatic);
    this.scene.add(this.grid);

    const rect = canvas.parentElement?.getBoundingClientRect();
    const w = Math.max(1, rect?.width || 800);
    const h = Math.max(1, rect?.height || 600);
    this.camera = new THREE.PerspectiveCamera(42, w / h, 0.01, 2000);
    this.camera.position.set(2.4, 1.8, 3.0);
    this.renderer.setSize(w, h, false);

    this.controls = new OrbitControls(this.camera, canvas);
    this.controls.enableDamping = true;
    this.controls.dampingFactor = 0.07;
    this.controls.autoRotate = true;
    this.controls.autoRotateSpeed = 1.25;
    this.controls.target.set(0, 0.3, 0);
    this.controls.addEventListener("start", () => {
      this.dirty = true;
      if (this.controls.autoRotate) {
        this.controls.autoRotate = false;
        this.onAutoRotateChange?.(false);
      }
    });
    this.controls.addEventListener("change", () => {
      this.dirty = true;
    });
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
      roughness: 0.55,
      metalness: 0.08,
      flatShading: true,
      side: THREE.DoubleSide,
    });

    this.setLightingPreset("dramatic");

    this.resizeObserver = new ResizeObserver(() => this.resize());
    if (canvas.parentElement) {
      this.resizeObserver.observe(canvas.parentElement);
    }
    this.loop();
  }

  private createGrid(rig: StudioLightRig): THREE.GridHelper {
    const grid = new THREE.GridHelper(10, 24, rig.gridCenter, rig.gridLines);
    const mats = Array.isArray(grid.material) ? grid.material : [grid.material];
    for (const m of mats) {
      m.transparent = true;
      m.opacity = 0.45;
    }
    grid.visible = this.showGrid;
    return grid;
  }

  private getStudioEnv(preset: LightingPreset): THREE.Texture {
    const cached = this.envTextures.get(preset);
    if (cached) return cached;
    const envScene = buildLightformerStudio(preset);
    const tex = this.pmrem.fromScene(envScene, 0.035).texture;
    envScene.traverse((obj) => {
      if (obj instanceof THREE.Mesh) {
        obj.geometry.dispose();
        (obj.material as THREE.Material).dispose();
      }
    });
    this.envTextures.set(preset, tex);
    return tex;
  }

  public setLightingPreset(preset: LightingPreset): void {
    this.activePreset = preset;
    const rig = RIGS[preset];
    this.scene.environment = this.getStudioEnv(preset);
    this.keyLight.color.setHex(rig.keyColor);
    this.keyLight.intensity = rig.keyIntensity;
    this.rimLight.color.setHex(rig.rimColor);
    this.rimLight.intensity = rig.rimIntensity;
    this.hemiLight.color.setHex(rig.hemiSky);
    this.hemiLight.groundColor.setHex(rig.hemiGround);
    this.hemiLight.intensity = rig.hemiIntensity;
    this.renderer.toneMappingExposure = rig.exposure;
    this.shadowMat.opacity = rig.shadowOpacity;

    const prevPos = this.grid.position.clone();
    const prevScale = this.grid.scale.clone();
    this.scene.remove(this.grid);
    this.grid.dispose();
    this.grid = this.createGrid(rig);
    this.grid.position.copy(prevPos);
    this.grid.scale.copy(prevScale);
    this.scene.add(this.grid);
    this.dirty = true;
  }

  public getLightingPreset(): LightingPreset {
    return this.activePreset;
  }

  public setAutoRotate(enabled: boolean): void {
    this.controls.autoRotate = enabled;
    this.dirty = true;
  }

  private resize(): void {
    const parent = this.canvas.parentElement;
    if (!parent) return;
    const w = Math.max(1, parent.clientWidth);
    const h = Math.max(1, parent.clientHeight);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    this.renderer.setSize(w, h, false);
    this.dirty = true;
  }

  private loop = (): void => {
    this.animFrameId = requestAnimationFrame(this.loop);
    const dt = Math.min(this.clock.getDelta(), 0.1);
    if (this.animation && this.isPlaying) {
      this.animation.advance(dt);
      this.invalidateAnimationFrame();
    }
    const moved = this.controls.update();
    if (moved || this.controls.autoRotate || this.dirty) {
      this.dirty = false;
      this.renderer.render(this.scene, this.camera);
    }
  };

  public async loadPreviewGlb(
    glbBuffer: ArrayBuffer,
    preserveCamera: boolean,
    isCurrent: () => boolean,
  ): Promise<ViewportAnimationState | null> {
    const parsed = await this.loader.parseAsync(glbBuffer, "");
    if (!isCurrent()) {
      this.disposeModel(parsed.scene);
      return null;
    }
    this.clearCurrentModel();

    const root = new THREE.Group();
    root.add(parsed.scene);
    this.scene.add(root);
    this.modelRoot = root;

    this.originalMaterials.clear();
    this.morphHandles = [];

    root.traverse((obj) => {
      if (obj instanceof THREE.Mesh) {
        obj.castShadow = true;
        obj.receiveShadow = true;
        this.originalMaterials.set(obj, obj.material);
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

    this.clips = parsed.animations;
    if (this.clips.length > 0) {
      this.animation = new PreviewAnimation(parsed.scene);
      this.selectClip(0);
      this.isPlaying = true;
    }

    if (preserveCamera) this.rebuildBoundsAndStage(this.computeModelBox());
    else this.resetCamera();

    if (this.shadingMode !== "meshlets") {
      this.applyShadingToModel(this.shadingMode);
    }
    this.renderer.shadowMap.needsUpdate = true;
    this.dirty = true;

    return {
      clips: this.clips.map((c, idx) => ({
        name: c.name || `Clip #${idx}`,
        duration: c.duration,
        unsupportedPointerTracks: unsupportedPointerTracks(c),
      })),
      morphs: this.morphHandles,
    };
  }

  public get meshletVisibility(): string {
    return previewVisibility(this.modelRoot?.children[0]);
  }

  public setMeshletOverlay(positions: Float32Array, normals: Float32Array, colors: Float32Array): void {
    this.clearMeshletMesh();
    const geom = new THREE.BufferGeometry();
    geom.setAttribute("position", new THREE.BufferAttribute(positions, 3));
    geom.setAttribute("normal", new THREE.BufferAttribute(normals, 3));
    geom.setAttribute("color", new THREE.BufferAttribute(colors, 3));
    geom.computeBoundingSphere();

    const mesh = new THREE.Mesh(geom, this.meshletMaterial);
    mesh.castShadow = true;
    mesh.receiveShadow = true;
    this.scene.add(mesh);
    this.meshletMesh = mesh;
    if (this.modelRoot) {
      this.modelRoot.visible = false;
    }
    this.shadingMode = "meshlets";
    this.renderer.shadowMap.needsUpdate = true;
    this.dirty = true;
  }

  public setShadingMode(mode: ShadingMode): void {
    this.shadingMode = mode;
    if (mode === "meshlets") {
      if (this.modelRoot) this.modelRoot.visible = false;
      if (this.meshletMesh) this.meshletMesh.visible = true;
      this.renderer.shadowMap.needsUpdate = true;
      this.dirty = true;
      return;
    }
    if (this.meshletMesh) this.meshletMesh.visible = false;
    if (this.modelRoot) {
      this.modelRoot.visible = true;
      this.applyShadingToModel(mode);
    }
    this.renderer.shadowMap.needsUpdate = true;
    this.dirty = true;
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
    this.showGrid = visible;
    this.grid.visible = visible;
    this.dirty = true;
  }

  public setBoundsVisible(visible: boolean): void {
    this.showBounds = visible;
    if (this.boxHelper) {
      this.boxHelper.visible = visible;
    }
    this.dirty = true;
  }

  public selectClip(index: number): void {
    const clip = this.clips[index];
    if (!this.animation || !clip) return;
    this.animation.select(clip);
    this.invalidateAnimationFrame();
  }

  public setPlaying(playing: boolean): void {
    this.isPlaying = playing;
    this.dirty = true;
  }

  public scrubTo(seconds: number): void {
    if (!this.animation) return;
    this.animation.seek(seconds);
    this.invalidateAnimationFrame();
  }

  private invalidateAnimationFrame(): void {
    if (this.animation) {
      this.onAnimTick?.(this.animation.time, this.animation.duration);
    }
    this.renderer.shadowMap.needsUpdate = true;
    this.dirty = true;
  }

  public setMorphWeight(index: number, weight: number): void {
    const handle = this.morphHandles[index];
    if (!handle || !handle.mesh.morphTargetInfluences) return;
    handle.weight = weight;
    handle.mesh.morphTargetInfluences[handle.index] = weight;
    this.renderer.shadowMap.needsUpdate = true;
    this.dirty = true;
  }

  public resetCamera(): void {
    const box = this.computeModelBox();
    this.rebuildBoundsAndStage(box);
    if (!box) {
      this.camera.near = 0.01;
      this.camera.far = 2000;
      this.camera.updateProjectionMatrix();
      this.camera.position.set(2.4, 1.8, 3.0);
      this.controls.target.set(0, 0.3, 0);
      this.controls.minDistance = 0;
      this.controls.maxDistance = Infinity;
      this.controls.update();
      this.dirty = true;
      return;
    }
    const center = box.getCenter(new THREE.Vector3());
    const size = box.getSize(new THREE.Vector3());
    const radius = Math.max(size.length() * 0.5, 0.1);
    const fovRad = THREE.MathUtils.degToRad(this.camera.fov);
    const dist = (radius / Math.sin(fovRad * 0.5)) * 1.12;

    this.camera.near = Math.max(radius * 0.002, 0.001);
    this.camera.far = Math.max(radius * 60, 100);
    this.camera.updateProjectionMatrix();

    const dir = new THREE.Vector3(0.55, 0.32, 0.92).normalize();
    this.camera.position.copy(center).addScaledVector(dir, dist);
    this.controls.target.copy(center);
    this.controls.minDistance = radius * 0.15;
    this.controls.maxDistance = radius * 16;
    this.controls.update();
    this.dirty = true;
  }

  private computeModelBox(): THREE.Box3 | null {
    return visibleMeshBounds(this.modelRoot?.children[0]);
  }

  private rebuildBoundsAndStage(box: THREE.Box3 | null): void {
    if (this.boxHelper) {
      this.scene.remove(this.boxHelper);
      this.boxHelper.dispose();
      this.boxHelper = null;
    }
    if (!box) return;
    const center = box.getCenter(new THREE.Vector3());
    const size = box.getSize(new THREE.Vector3());
    const maxDim = Math.max(size.x, size.y, size.z, 0.5);
    const radius = Math.max(size.length() * 0.5, 0.25);

    const gridScale = Math.pow(2, Math.round(Math.log2(Math.max(maxDim * 2.6, 2))));
    this.grid.scale.setScalar(gridScale / 10);
    this.grid.position.set(center.x, box.min.y - 0.002 * radius, center.z);

    this.shadowPlane.position.set(center.x, box.min.y - 0.001 * radius, center.z);
    this.shadowPlane.scale.setScalar(radius * 10);

    // Fit directional key shadow camera tightly around the asset for razor-sharp soft shadows.
    this.keyLight.target.position.copy(center);
    this.keyLight.position.set(
      center.x + radius * 1.9,
      center.y + radius * 2.8,
      center.z + radius * 2.1,
    );
    const cam = this.keyLight.shadow.camera;
    const pad = radius * 1.85;
    cam.left = -pad;
    cam.right = pad;
    cam.top = pad;
    cam.bottom = -pad;
    cam.near = radius * 0.2;
    cam.far = radius * 9.0;
    cam.updateProjectionMatrix();

    this.rimLight.position.set(
      center.x - radius * 2.5,
      center.y + radius * 1.4,
      center.z - radius * 2.2,
    );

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
    this.animation?.stop();
    this.animation = null;
    this.clips = [];
    this.morphHandles = [];

    if (!this.modelRoot) return;
    this.scene.remove(this.modelRoot);
    this.disposeModel(this.modelRoot);
    this.originalMaterials.clear();
    this.modelRoot = null;
  }

  public clearPreview(): void {
    this.clearCurrentModel();
    this.rebuildBoundsAndStage(this.computeModelBox());
    this.renderer.shadowMap.needsUpdate = true;
    this.dirty = true;
  }

  private disposeModel(root: THREE.Object3D): void {
    root.traverse((obj) => {
      if (obj instanceof THREE.Mesh) {
        obj.geometry.dispose();
        const orig = this.originalMaterials.get(obj) ?? obj.material;
        const mats = Array.isArray(orig) ? orig : [orig];
        for (const m of mats) disposeMaterial(m);
      }
    });
  }

  public dispose(): void {
    cancelAnimationFrame(this.animFrameId);
    this.resizeObserver.disconnect();
    this.clearCurrentModel();
    for (const tex of this.envTextures.values()) {
      tex.dispose();
    }
    this.pmrem.dispose();
    this.shadowPlane.geometry.dispose();
    this.shadowMat.dispose();
    this.normalMaterial.dispose();
    this.uvCheckerMaterial.dispose();
    this.uvTexture.dispose();
    this.meshletMaterial.dispose();
    this.controls.dispose();
    this.renderer.dispose();
  }
}

/** Builds a high-dynamic-range Lightformer studio room for crisp PBR reflections. */
function buildLightformerStudio(preset: LightingPreset): THREE.Scene {
  const studio = new THREE.Scene();

  const bg =
    preset === "bright"
      ? 0xdce3ed
      : preset === "warm"
        ? 0x1e1916
        : preset === "studio"
          ? 0x1c222d
          : 0x0b0e14;
  studio.background = new THREE.Color(bg);

  const addPanel = (
    colorHex: number,
    intensity: number,
    pos: [number, number, number],
    scale: [number, number, number],
    lookAt: [number, number, number] = [0, 0, 0],
  ) => {
    const mat = new THREE.MeshBasicMaterial({
      color: new THREE.Color(colorHex).multiplyScalar(intensity),
      side: THREE.DoubleSide,
    });
    const mesh = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), mat);
    mesh.position.set(pos[0], pos[1], pos[2]);
    mesh.scale.set(scale[0], scale[1], scale[2]);
    mesh.lookAt(lookAt[0], lookAt[1], lookAt[2]);
    studio.add(mesh);
  };

  if (preset === "dramatic") {
    // Overhead softbox + high-contrast cyan & warm amber rim lightbars
    addPanel(0xffffff, 5.2, [0, 8, 2], [9, 6, 1]);
    addPanel(0x55d8ff, 4.6, [-9, 2.5, -5], [4, 10, 1]);
    addPanel(0xffb55a, 4.2, [9, 2, 4], [4, 9, 1]);
    addPanel(0xdbe8ff, 2.2, [0, 1.5, 9], [10, 3, 1]);
    addPanel(0x283448, 1.2, [0, -6, 0], [18, 18, 1]);
  } else if (preset === "warm") {
    addPanel(0xfff4e0, 4.6, [1, 8, 2], [11, 8, 1]);
    addPanel(0xffcb85, 3.4, [8, 3, 5], [6, 8, 1]);
    addPanel(0xa2d4f0, 2.5, [-9, 3, -4], [6, 8, 1]);
    addPanel(0xfff1dc, 2.0, [-3, 1.5, 8], [7, 4, 1]);
    addPanel(0x40342b, 1.1, [0, -6, 0], [18, 18, 1]);
  } else if (preset === "bright") {
    addPanel(0xffffff, 3.4, [0, 9, 0], [14, 14, 1]);
    addPanel(0xf5f9ff, 2.6, [9, 3, 5], [10, 9, 1]);
    addPanel(0xe6f0ff, 2.4, [-9, 3, 4], [10, 9, 1]);
    addPanel(0xffffff, 2.2, [0, 2, -9], [12, 8, 1]);
    addPanel(0xd0d8e4, 1.6, [0, -6, 0], [20, 20, 1]);
  } else {
    // Balanced neutral studio softboxes
    addPanel(0xffffff, 4.8, [0, 8, 1], [11, 8, 1]);
    addPanel(0xd8ecff, 3.2, [-9, 3, 3], [6, 9, 1]);
    addPanel(0xfff2e0, 3.0, [9, 3, 4], [6, 9, 1]);
    addPanel(0xb8d4f2, 2.4, [0, 2, -9], [10, 5, 1]);
    addPanel(0x303846, 1.2, [0, -6, 0], [18, 18, 1]);
  }

  return studio;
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

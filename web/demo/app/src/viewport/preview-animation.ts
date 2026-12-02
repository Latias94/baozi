import {
  AnimationMixer,
  BooleanKeyframeTrack,
  type AnimationAction,
  type AnimationClip,
  type Object3D,
} from "three";

export class PreviewAnimation {
  private readonly mixer: AnimationMixer;
  private action: AnimationAction | null = null;
  private endsWithVisibilityKey = false;
  private loopOverflow = 0;

  constructor(root: Object3D) {
    this.mixer = new AnimationMixer(root);
  }

  get time(): number {
    return this.action?.time ?? 0;
  }

  get duration(): number {
    return this.action?.getClip().duration ?? 0;
  }

  select(clip: AnimationClip): void {
    this.action?.stop();
    this.action = this.mixer.clipAction(clip).reset().play();
    this.endsWithVisibilityKey = clip.tracks.some(
      (track) => track instanceof BooleanKeyframeTrack && track.times.at(-1) === clip.duration,
    );
    this.seek(0);
  }

  advance(delta: number): void {
    const duration = this.duration;
    if (duration === 0 || delta === 0) return;
    const elapsed = delta + this.loopOverflow;
    const nextTime = this.time + elapsed;
    this.loopOverflow = 0;
    if (this.endsWithVisibilityKey && this.time < duration && nextTime >= duration) {
      this.seek(duration);
      this.loopOverflow = nextTime - duration;
    } else {
      this.mixer.update(elapsed);
    }
  }

  seek(seconds: number): void {
    if (!this.action) return;
    this.loopOverflow = 0;
    this.action.time = Math.min(Math.max(0, seconds), this.duration);
    this.mixer.update(0);
  }

  stop(): void {
    this.action?.stop();
    this.action = null;
  }
}

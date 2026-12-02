import type { StudioViewport, ViewportAnimationState } from "../viewport/viewer";

export class AnimationDock {
  private readonly dock = document.getElementById("anim-dock") as HTMLElement;
  private readonly play = document.getElementById("anim-play-btn") as HTMLButtonElement;
  private readonly clips = document.getElementById("anim-clip-select") as HTMLSelectElement;
  private readonly scrubber = document.getElementById("anim-scrubber") as HTMLInputElement;
  private readonly time = document.getElementById("anim-time") as HTMLElement;
  private readonly morphRow = document.getElementById("morph-row") as HTMLElement;
  private readonly hint = document.getElementById("anim-preview-hint") as HTMLElement;
  private readonly viewport: StudioViewport;
  private playing = true;
  private clipHints: number[] = [];

  constructor(viewport: StudioViewport) {
    this.viewport = viewport;
    this.play.addEventListener("click", () => this.setPlaying(!this.playing));
    this.clips.addEventListener("change", () => {
      const index = Number(this.clips.value);
      viewport.selectClip(index);
      this.updateHint(index);
    });
    this.scrubber.addEventListener("input", () => {
      this.setPlaying(false);
      viewport.scrubTo(this.scrubber.valueAsNumber);
    });
  }

  configure({ clips, morphs }: ViewportAnimationState): void {
    this.dock.hidden = clips.length === 0 && morphs.length === 0;
    this.dock.querySelector<HTMLElement>(".anim-row")!.hidden = clips.length === 0;
    this.clips.replaceChildren(...clips.map((clip, index) =>
      new Option(`${clip.name} (${clip.duration.toFixed(1)}s)`, String(index)),
    ));
    this.clipHints = clips.map((clip) => clip.unsupportedPointerTracks);
    this.updateHint(0);
    if (clips.length > 0) {
      this.setPlaying(true);
      this.updateTime(0, clips[0].duration);
    }

    this.morphRow.hidden = morphs.length === 0;
    this.morphRow.replaceChildren(...morphs.slice(0, 6).map((morph, index) => {
      const label = document.createElement("label");
      label.className = "morph-chip";
      const caption = document.createElement("span");
      caption.textContent = morph.name;
      const input = document.createElement("input");
      input.type = "range";
      input.min = "0";
      input.max = "1";
      input.step = "0.01";
      input.valueAsNumber = morph.weight;
      input.addEventListener("input", () => {
        this.viewport.setMorphWeight(index, input.valueAsNumber);
      });
      label.append(caption, input);
      return label;
    }));
  }

  private updateHint(index: number): void {
    const count = this.clipHints[index] ?? 0;
    this.hint.hidden = count === 0;
    this.hint.textContent = count === 0
      ? ""
      : `${count} pointer ${count === 1 ? "track is" : "tracks are"} not previewed for this clip.`;
  }

  updateTime(time: number, duration: number): void {
    const max = String(duration);
    if (this.scrubber.max !== max) this.scrubber.max = max;
    this.scrubber.valueAsNumber = time;
    this.time.textContent = `${time.toFixed(2)} / ${duration.toFixed(2)}s`;
  }

  private setPlaying(playing: boolean): void {
    this.playing = playing;
    this.play.textContent = playing ? "Pause" : "Play";
    this.viewport.setPlaying(playing);
  }
}

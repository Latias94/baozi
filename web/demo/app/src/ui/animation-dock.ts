import type { StudioViewport, ViewportAnimationState } from "../viewport/viewer";

export class AnimationDock {
  private readonly dock = document.getElementById("anim-dock") as HTMLElement;
  private readonly play = document.getElementById("anim-play-btn") as HTMLButtonElement;
  private readonly clips = document.getElementById("anim-clip-select") as HTMLSelectElement;
  private readonly scrubber = document.getElementById("anim-scrubber") as HTMLInputElement;
  private readonly time = document.getElementById("anim-time") as HTMLElement;
  private readonly morphRow = document.getElementById("morph-row") as HTMLElement;
  private playing = true;

  constructor(private readonly viewport: StudioViewport) {
    this.play.addEventListener("click", () => this.setPlaying(!this.playing));
    this.clips.addEventListener("change", () => viewport.selectClip(Number(this.clips.value)));
    this.scrubber.addEventListener("input", () => {
      this.setPlaying(false);
      viewport.scrubTo(this.scrubber.valueAsNumber);
    });
  }

  configure({ clips, morphs }: ViewportAnimationState): void {
    this.dock.hidden = clips.length === 0 && morphs.length === 0;
    this.dock.querySelector<HTMLElement>(".anim-row")!.hidden = clips.length === 0;
    if (clips.length > 0) {
      this.clips.innerHTML = clips
        .map((clip, index) => `<option value="${index}">${clip.name} (${clip.duration.toFixed(1)}s)</option>`)
        .join("");
      this.setPlaying(true);
      this.updateTime(0, clips[0].duration);
    }

    this.morphRow.hidden = morphs.length === 0;
    this.morphRow.innerHTML = morphs
      .slice(0, 6)
      .map(
        (morph, index) => `<label class="morph-chip">
          <span>${morph.name}</span>
          <input type="range" min="0" max="1" step="0.01" value="${morph.weight}" data-morph-idx="${index}" />
        </label>`,
      )
      .join("");
    this.morphRow.querySelectorAll<HTMLInputElement>("input[data-morph-idx]").forEach((input) => {
      input.addEventListener("input", () => {
        this.viewport.setMorphWeight(Number(input.dataset.morphIdx), input.valueAsNumber);
      });
    });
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

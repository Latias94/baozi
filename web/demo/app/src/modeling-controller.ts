import type { BziPresetId } from "./bzi-presets.ts";
import type { SceneCoordinator } from "./scene-coordinator.ts";
import type { ModelPanelState } from "./ui/model-panel.ts";
import {
  workerFailure, type HeadToken, type ModelingEdit, type ModelingOutcome,
  type ModelingPngOptions, type ModelCommand, type WorkerResults,
} from "./worker/protocol.ts";

interface Options {
  worker: { model<T extends ModelCommand>(command: T): Promise<WorkerResults[T["op"]]> };
  scenes: SceneCoordinator;
  onChange(state: ModelPanelState): void;
  onPreview(outcome: ModelingOutcome, preserveCamera: boolean): Promise<void>;
  onPng(bytes: ArrayBuffer): void;
  loadPreset(id: BziPresetId): string;
}

type Mutation = ModelingEdit extends infer Command
  ? Command extends ModelingEdit ? Omit<Command, "expectedHead"> : never
  : never;

export class ModelingController {
  private readonly preUndoCommits: string[] = [];
  private pending = 0;
  private sourceVersion = 0;
  private historyVersion = 0;
  private validationTimer: ReturnType<typeof setTimeout> | undefined;
  private committedSource: string | null = null;
  private state: ModelPanelState = {
    source: "", preset: null, head: null, recipeDigest: null, validation: null,
    params: [], diagnostics: [], status: "", busy: false, canUndo: false, canRedo: false,
    historyTruncated: false,
  };

  private readonly options: Options;

  constructor(options: Options) {
    this.options = options;
  }

  refresh(): void {
    const { head, source } = this.state;
    this.options.onChange({
      ...this.state, busy: this.pending > 0, canRedo: this.preUndoCommits.length > 0,
      canRenderPng: head?.recipe_rev != null && this.options.scenes.visibleRevision?.sourceKind === "bzi",
      canEditParams: head?.recipe_rev != null && source === this.committedSource,
    });
  }

  input(source: string): void {
    if (source === this.state.source) return;
    this.clearRedo();
    this.updateSource(source);
  }

  selectPreset(id: BziPresetId): void {
    if (this.pending) return;
    this.clearRedo();
    this.committedSource = null;
    this.state.preset = id;
    this.updateSource(this.options.loadPreset(id));
    this.enqueue(async () => {
      const { revision } = await this.options.worker.model({ op: "resetBzi" });
      Object.assign(this.state, { head: null, recipeDigest: null, canUndo: false, historyTruncated: false });
      this.options.scenes.acknowledge(revision);
    });
  }

  build(): void {
    if (this.pending || !this.state.source.trim()) return;
    this.clearRedo();
    this.submit({ op: "applyBzi", source: this.state.source });
  }

  format(): void {
    if (this.pending || !this.state.source.trim()) return;
    const { source } = this.state;
    const version = this.sourceVersion;
    this.enqueue(async () => {
      const formatted = await this.options.worker.model({ op: "formatBzi", source });
      if (version === this.sourceVersion && formatted !== source) this.input(formatted);
    });
  }

  setParam(name: string, valueJson: string): void {
    if (this.state.head?.recipe_rev == null || this.state.source !== this.committedSource) return;
    this.clearRedo();
    this.submit({ op: "setBziParam", name, valueJson });
  }

  undo(): void {
    if (this.pending || !this.state.canUndo) return;
    this.submit({ op: "undoBzi" });
  }

  redo(): void {
    const target = this.preUndoCommits.at(-1);
    if (this.pending || !target) return;
    this.submit({ op: "rollbackBzi", target });
  }

  renderPng(options?: ModelingPngOptions): void {
    const visibleRevision = this.options.scenes.visibleRevision;
    if (this.pending || !this.state.head?.recipe_rev || visibleRevision?.sourceKind !== "bzi") return;
    this.enqueue(async () => {
      if (!this.options.scenes.isVisible(visibleRevision)) return;
      this.state.status = `Rendering ${options?.mode ?? "clay"} preview…`;
      this.refresh();
      const bytes = await this.options.worker.model({ op: "renderBziPng", visibleRevision, options });
      this.state.status = "";
      this.options.onPng(bytes);
    });
  }

  private clearRedo(): void {
    this.preUndoCommits.length = 0;
    this.historyVersion++;
  }

  private updateSource(source: string, committedParams?: ModelingOutcome["params"]): void {
    const version = ++this.sourceVersion;
    this.state.source = source;
    this.state.status = "";
    this.state.validation = null;
    this.state.diagnostics = [];
    this.state.params = committedParams ?? [];
    clearTimeout(this.validationTimer);
    if (source.trim()) {
      if (committedParams) void this.validate(source, version);
      else this.validationTimer = setTimeout(() => void this.validate(source, version), 250);
    }
    this.refresh();
  }

  private async validate(source: string, version: number): Promise<void> {
    try {
      const checked = await this.options.worker.model({ op: "checkBzi", source });
      if (version !== this.sourceVersion) return;
      this.state.validation = checked;
      this.state.diagnostics = checked.diagnostics;
      this.state.params = checked.params;
      this.refresh();
    } catch (error) {
      if (version === this.sourceVersion) this.showFailure(error);
    }
  }

  private submit(command: Mutation): void {
    const version = this.sourceVersion;
    const paramName = command.op === "setBziParam" ? command.name : undefined;
    this.enqueue(async () => {
      if (paramName !== undefined && this.state.source !== this.committedSource) return;
      const oldHead = this.state.head;
      const historyVersion = this.historyVersion;
      const operationVersion = this.sourceVersion;
      if (command.op === "applyBzi" && operationVersion !== version) return;
      this.state.status = command.op === "applyBzi" ? "Building model…" : "Updating model…";
      this.refresh();
      let outcome: ModelingOutcome;
      try {
        outcome = await this.options.worker.model({ ...command, expectedHead: oldHead });
      } catch (error) {
        if (operationVersion === this.sourceVersion) this.showFailure(error);
        return;
      }
      if (oldHead && oldHead.store_instance_id !== outcome.head.store_instance_id) this.clearRedo();
      else if (historyVersion === this.historyVersion) this.updateHistory(command, oldHead);
      this.committedSource = outcome.genesis ? null : outcome.source;
      this.state.head = outcome.head;
      this.state.recipeDigest = outcome.recipe_digest;
      this.state.canUndo = outcome.can_undo;
      this.state.historyTruncated = outcome.history_truncated;
      if (operationVersion === this.sourceVersion) {
        this.state.status = "";
        if (!outcome.genesis && this.state.source !== outcome.source) {
          this.updateSource(outcome.source, outcome.params);
        } else if (!outcome.genesis) {
          this.state.params = outcome.params;
        }
      }
      await this.options.onPreview(outcome, command.op === "setBziParam");
    }, paramName);
  }

  private updateHistory(command: Mutation, oldHead: HeadToken | null): void {
    if (command.op === "undoBzi" && oldHead?.head_commit) this.preUndoCommits.push(oldHead.head_commit);
    if (command.op === "rollbackBzi") this.preUndoCommits.pop();
  }

  private enqueue(run: () => Promise<void>, key?: string): void {
    this.pending++;
    this.refresh();
    void this.options.scenes.enqueue(run, key).catch((error) => this.showFailure(error)).finally(() => {
      this.pending--;
      this.refresh();
    });
  }

  private showFailure(error: unknown): void {
    const failure = workerFailure(error);
    this.state.status = failure.message;
    if (failure.diagnostics.length) this.state.diagnostics = failure.diagnostics;
    if (failure.head) this.state.head = failure.head;
    if (failure.diagnostics.some((diagnostic) => diagnostic.severity === "error")) {
      this.state.validation = {
        passed: false, diagnostics: failure.diagnostics, dropped_diagnostics: 0,
        max_dropped_severity: null, lowered_digest: null, params: [...this.state.params],
      };
    }
    this.refresh();
  }
}

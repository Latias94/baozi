import type { BziPresetId } from "./bzi-presets.ts";
import type { ModelPanelState } from "./ui/model-panel.ts";
import {
  workerFailure, type HeadToken, type ModelingEdit, type ModelingOutcome, type SceneRevision,
  type ModelCommand, type WorkerResults,
} from "./worker/protocol.ts";

/** File and modeling previews share one revision order across the worker and viewport. */
export class SceneRevisions {
  private issued = 0;
  private newestFile = 0;
  private accepted: SceneRevision | null = null;

  next(sourceKind: SceneRevision["sourceKind"], fileLoad = false): SceneRevision {
    const revision = { sourceKind, sourceRevision: ++this.issued };
    if (fileLoad) this.newestFile = revision.sourceRevision;
    return revision;
  }

  isLatest(revision: SceneRevision): boolean {
    return revision.sourceRevision === this.issued;
  }

  supersededByFile(revision: SceneRevision): boolean {
    return revision.sourceRevision < this.newestFile;
  }

  accept(revision: SceneRevision): boolean {
    if (this.accepted && revision.sourceRevision <= this.accepted.sourceRevision) return false;
    this.accepted = revision;
    return true;
  }

  isCurrent(revision: SceneRevision): boolean {
    return revision.sourceRevision === this.accepted?.sourceRevision
      && revision.sourceKind === this.accepted.sourceKind;
  }
}

interface Options {
  worker: { model<T extends ModelCommand>(command: T): Promise<WorkerResults[T["op"]]> };
  revisions: SceneRevisions;
  onChange(state: ModelPanelState): void;
  onPreview(outcome: ModelingOutcome, preserveCamera: boolean): Promise<void>;
  onPng(bytes: ArrayBuffer): void;
  loadPreset(id: BziPresetId): string;
}

type Mutation = ModelingEdit extends infer Command
  ? Command extends ModelingEdit ? Omit<Command, "expectedHead" | "revision"> : never
  : never;

type QueueEntry = {
  paramName?: string;
  run(): Promise<void>;
};

export class ModelingController {
  private readonly preUndoCommits: string[] = [];
  private readonly pending: QueueEntry[] = [];
  private running = false;
  private sourceVersion = 0;
  private historyVersion = 0;
  private validationTimer: ReturnType<typeof setTimeout> | undefined;
  private committedSource: string | null = null;
  private state: ModelPanelState = {
    source: "", preset: null, head: null, recipeDigest: null, validation: null,
    params: [], diagnostics: [], status: "", busy: false, canUndo: false, canRedo: false,
  };

  private readonly options: Options;

  constructor(options: Options) {
    this.options = options;
  }

  refresh(): void {
    const { head, source } = this.state;
    this.options.onChange({
      ...this.state, canRedo: this.preUndoCommits.length > 0,
      canRenderPng: head?.recipe_rev != null,
      canEditParams: head?.recipe_rev != null && source === this.committedSource,
    });
  }

  input(source: string): void {
    if (source === this.state.source) return;
    this.clearRedo();
    this.updateSource(source);
  }

  selectPreset(id: BziPresetId): void {
    if (this.running) return;
    this.clearRedo();
    this.enqueue({ run: async () => {
      await this.options.worker.model({ op: "resetBzi" });
      this.committedSource = null;
      Object.assign(this.state, { preset: id, head: null, recipeDigest: null, canUndo: false, params: [] });
      this.updateSource(this.options.loadPreset(id));
    } });
  }

  build(): void {
    if (this.running || !this.state.source.trim()) return;
    this.clearRedo();
    this.submit({ op: "applyBzi", source: this.state.source });
  }

  format(): void {
    if (this.running || !this.state.source.trim()) return;
    const { source } = this.state;
    const version = this.sourceVersion;
    this.enqueue({ run: async () => {
      const formatted = await this.options.worker.model({ op: "formatBzi", source });
      if (version !== this.sourceVersion) return;
      if (formatted !== source) this.input(formatted);
    } });
  }

  setParam(name: string, valueJson: string): void {
    if (this.state.head?.recipe_rev == null || this.state.source !== this.committedSource) return;
    this.clearRedo();
    this.submit({ op: "setBziParam", name, valueJson });
  }

  undo(): void {
    if (this.running || !this.state.canUndo) return;
    this.submit({ op: "undoBzi" });
  }

  redo(): void {
    const target = this.preUndoCommits.at(-1);
    if (this.running || !target) return;
    this.submit({ op: "rollbackBzi", target });
  }

  renderPng(): void {
    if (this.running || !this.state.head?.recipe_rev) return;
    this.enqueue({ run: async () => {
      this.state.status = "Rendering clay preview…";
      this.refresh();
      const bytes = await this.options.worker.model({ op: "renderBziPng", style: "clay" });
      this.state.status = "";
      this.options.onPng(bytes);
    } });
  }

  private clearRedo(): void {
    this.preUndoCommits.length = 0;
    this.historyVersion++;
  }

  private updateSource(source: string): void {
    const version = ++this.sourceVersion;
    this.state.source = source;
    this.state.status = "";
    this.state.validation = null;
    this.state.diagnostics = [];
    clearTimeout(this.validationTimer);
    if (source.trim()) {
      this.validationTimer = setTimeout(() => void this.validate(source, version), 250);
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
    const revision = this.options.revisions.next("model");
    const version = this.sourceVersion;
    const paramName = command.op === "setBziParam" ? command.name : undefined;
    this.enqueue({ paramName, run: async () => {
      if (this.options.revisions.supersededByFile(revision)) return;
      if (paramName !== undefined && this.state.source !== this.committedSource) return;
      const oldHead = this.state.head;
      const historyVersion = this.historyVersion;
      // Invalidate checks of the previous snapshot. Pending param edits still use the
      // latest committed HEAD and never abort the worker that owns the Session.
      clearTimeout(this.validationTimer);
      const currentVersion = this.sourceVersion;
      if (command.op === "applyBzi" && currentVersion !== version) return;
      const operationVersion = ++this.sourceVersion;
      this.state.status = command.op === "applyBzi" ? "Building model…" : "Updating model…";
      this.refresh();
      try {
        const outcome = await this.options.worker.model({ ...command, expectedHead: oldHead, revision });
        if (historyVersion === this.historyVersion) this.updateHistory(command, oldHead);
        const previousSource = this.state.source;
        this.committedSource = outcome.genesis ? null : outcome.source;
        this.state.head = outcome.head;
        this.state.recipeDigest = outcome.recipe_digest;
        this.state.canUndo = outcome.can_undo;
        this.state.status = "";
        if (operationVersion === this.sourceVersion) {
          this.state.source = outcome.genesis ? previousSource : outcome.source;
          this.state.params = outcome.params;
          this.state.diagnostics = [];
          this.state.validation = outcome.genesis ? null : {
            passed: true, diagnostics: [], dropped_diagnostics: 0, max_dropped_severity: null,
            lowered_digest: outcome.recipe_digest, params: outcome.params,
          };
        }
        void this.options.onPreview(outcome, command.op === "setBziParam")
          .catch((error) => {
            if (this.options.revisions.isCurrent(outcome.revision)) this.showFailure(error);
          });
      } catch (error) {
        if (operationVersion === this.sourceVersion) this.showFailure(error);
      }
    } });
  }

  private updateHistory(command: Mutation, oldHead: HeadToken | null): void {
    if (command.op === "undoBzi" && oldHead?.head_commit) this.preUndoCommits.push(oldHead.head_commit);
    if (command.op === "rollbackBzi") this.preUndoCommits.pop();
  }

  private enqueue(entry: QueueEntry): void {
    if (entry.paramName !== undefined) {
      const index = this.pending.findIndex((pending) => pending.paramName === entry.paramName);
      if (index !== -1) this.pending.splice(index, 1);
    }
    this.pending.push(entry);
    if (!this.running) void this.drain();
  }

  private async drain(): Promise<void> {
    this.running = this.state.busy = true;
    this.refresh();
    for (let entry = this.pending.shift(); entry; entry = this.pending.shift()) {
      try {
        await entry.run();
      } catch (error) {
        this.showFailure(error);
      }
    }
    this.running = this.state.busy = false;
    this.refresh();
  }

  private showFailure(error: unknown): void {
    const failure = workerFailure(error);
    this.state.status = failure.message;
    this.state.diagnostics = failure.diagnostics;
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

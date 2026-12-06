import { sameSceneRevision, type SceneRevision } from "./worker/protocol.ts";

interface QueuedWrite {
  key?: string;
  run(): Promise<void>;
  resolve(): void;
  reject(error: unknown): void;
}

interface PendingPreview {
  revision: SceneRevision;
  hasPreview: boolean;
  install(): Promise<void>;
}

/** Orders worker writes and their viewport installations, including retries. */
export class SceneCoordinator {
  private readonly queue: QueuedWrite[] = [];
  private writing = false;
  private workerRevision: SceneRevision | null = null;
  private viewportInstalledRevision: SceneRevision | null = null;
  private pendingPreview: PendingPreview | null = null;
  private hasPreview = false;
  private previewFailed = false;

  private readonly onReadinessChange: () => void;
  private readonly onPreviewFailure: (error: unknown) => void;

  constructor(onReadinessChange: () => void, onPreviewFailure: (error: unknown) => void) {
    this.onReadinessChange = onReadinessChange;
    this.onPreviewFailure = onPreviewFailure;
  }

  enqueue(run: () => Promise<void>, key?: string): Promise<void> {
    return new Promise((resolve, reject) => {
      if (key !== undefined) {
        // Keep the latest edit for each parameter within the current group of slider writes.
        for (let index = this.queue.length - 1; index >= 0; index--) {
          const pending = this.queue[index];
          if (pending.key === undefined) break;
          if (pending.key === key) {
            this.queue.splice(index, 1);
            pending.resolve();
            break;
          }
        }
      }
      this.queue.push({ run, resolve, reject, key });
      if (!this.writing) void this.drain();
    });
  }

  private async drain(): Promise<void> {
    this.writing = true;
    for (let entry = this.queue.shift(); entry; entry = this.queue.shift()) {
      try {
        await entry.run();
        entry.resolve();
      } catch (error) {
        entry.reject(error);
      }
    }
    this.writing = false;
  }

  get visibleRevision(): SceneRevision | null {
    return this.hasPreview && !this.pendingPreview && sameSceneRevision(this.workerRevision, this.viewportInstalledRevision)
      ? this.viewportInstalledRevision : null;
  }

  requireVisibleRevision(): SceneRevision {
    const revision = this.visibleRevision;
    if (revision === null) throw new Error("Wait for the viewport preview to install, or retry the preview if it failed.");
    return revision;
  }

  isVisible(revision: SceneRevision): boolean {
    return sameSceneRevision(this.visibleRevision, revision);
  }

  get canRetryPreview(): boolean {
    return this.previewFailed;
  }

  /** Some modeling commands change history without changing the active geometry. */
  acknowledge(revision: SceneRevision): void {
    if (this.pendingPreview) this.pendingPreview.revision = revision;
    else this.viewportInstalledRevision = revision;
    this.workerRevision = revision;
    this.onReadinessChange();
  }

  async install(revision: SceneRevision, hasPreview: boolean, install: () => Promise<void>): Promise<void> {
    this.workerRevision = revision;
    this.pendingPreview = { revision, hasPreview, install };
    this.previewFailed = false;
    this.onReadinessChange();
    return this.installPending();
  }

  retryPreview(): Promise<void> {
    return this.enqueue(async () => { await this.installPending(); });
  }

  private async installPending(): Promise<void> {
    const pending = this.pendingPreview;
    if (!pending) return;
    this.previewFailed = false;
    try {
      await pending.install();
    } catch (error) {
      this.previewFailed = true;
      this.onPreviewFailure(error);
      return;
    }
    this.pendingPreview = null;
    this.viewportInstalledRevision = pending.revision;
    this.hasPreview = pending.hasPreview;
    this.previewFailed = false;
    this.onReadinessChange();
  }
}

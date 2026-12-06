import type { InputFileEntry } from "./types.ts";

export interface ImportBundle {
  files: InputFileEntry[];
  primaryHint: string | null;
}

export class ImportBundles {
  private currentBundle: ImportBundle | null = null;
  private failedImportBundle: ImportBundle | null = null;

  get retryBundle(): ImportBundle | null {
    return this.failedImportBundle ?? this.currentBundle;
  }

  recordFailure(bundle: ImportBundle): void {
    this.failedImportBundle = bundle;
  }

  recordInstall(bundle: ImportBundle | null): void {
    this.currentBundle = bundle;
    if (this.failedImportBundle === bundle) this.failedImportBundle = null;
  }

  beginImport(): void {
    this.failedImportBundle = null;
  }
}

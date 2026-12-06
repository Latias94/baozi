import type { InputFileEntry } from "./types.ts";

export async function readFileList(fileList: ArrayLike<File>): Promise<InputFileEntry[]> {
  const entries: InputFileEntry[] = [];
  for (const file of Array.from(fileList)) {
    const name = file.webkitRelativePath || file.name;
    entries.push({ name, bytes: new Uint8Array(await file.arrayBuffer()) });
  }
  return entries;
}

export async function collectDroppedFiles(dataTransfer: DataTransfer): Promise<InputFileEntry[]> {
  const items = Array.from(dataTransfer.items || []);
  const entries: InputFileEntry[] = [];

  const readEntry = async (entry: FileSystemEntry, prefix: string): Promise<void> => {
    if (entry.isFile) {
      const file = await new Promise<File>((resolve, reject) =>
        (entry as FileSystemFileEntry).file(resolve, reject),
      );
      const path = prefix ? `${prefix}/${file.name}` : file.name;
      entries.push({ name: path, bytes: new Uint8Array(await file.arrayBuffer()) });
    } else if (entry.isDirectory) {
      const reader = (entry as FileSystemDirectoryEntry).createReader();
      const nextPrefix = prefix ? `${prefix}/${entry.name}` : entry.name;
      const children = await new Promise<FileSystemEntry[]>((resolve, reject) => {
        const all: FileSystemEntry[] = [];
        const pump = () => {
          reader.readEntries((batch) => {
            if (batch.length === 0) resolve(all);
            else {
              all.push(...batch);
              pump();
            }
          }, reject);
        };
        pump();
      });
      for (const child of children) {
        await readEntry(child, nextPrefix);
      }
    }
  };

  let usedEntries = false;
  for (const item of items) {
    const fsEntry = item.webkitGetAsEntry?.();
    if (fsEntry) {
      usedEntries = true;
      await readEntry(fsEntry, "");
    }
  }
  if (!usedEntries && dataTransfer.files.length > 0) {
    return readFileList(dataTransfer.files);
  }
  return entries;
}

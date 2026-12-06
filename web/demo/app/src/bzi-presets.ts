/// <reference types="vite/client" />

export const BZI_PRESETS = [
  { id: "bolted-flange", label: "Bolted flange", file: "bolted-flange.bzi" },
  { id: "windmill", label: "Windmill", file: "windmill.bzi" },
  { id: "trig-arch", label: "Trigonometric arch", file: "trig-arch.bzi" },
] as const;

export type BziPresetId = typeof BZI_PRESETS[number]["id"];

// Vite inlines the exact files that the native Rust and Node tests read from disk.
const rawSources = import.meta.env
  ? import.meta.glob<string>("./presets/*.bzi", { eager: true, query: "?raw", import: "default" })
  : {};

export function getBziPresetSource(id: BziPresetId): string {
  const path = `./presets/${presetFile(id)}`;
  const source = rawSources[path];
  if (source === undefined) throw new Error(`Missing bundled BZI preset: ${path}`);
  return source;
}

export function readBziPreset(id: BziPresetId, readFile: (url: URL, encoding: "utf8") => string): string {
  const path = `./presets/${presetFile(id)}`;
  return readFile(new URL(path, import.meta.url), "utf8");
}

function presetFile(id: BziPresetId): string {
  const preset = BZI_PRESETS.find((entry) => entry.id === id);
  if (!preset) throw new Error(`Unknown BZI preset: ${id}`);
  return preset.file;
}

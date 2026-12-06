import { WorkerCallError } from "./protocol.ts";

const MAX_SOURCE_BYTES = 4 * 1024 * 1024;

function fitsModelSourceBudget(source: string): boolean {
  if (source.length > MAX_SOURCE_BYTES) return false;
  let bytes = 0;
  for (let i = 0; i < source.length; i++) {
    const point = source.codePointAt(i)!;
    // Unpaired surrogates encode as the three-byte replacement character.
    bytes += point < 0x80 ? 1 : point < 0x800 ? 2 : point <= 0xffff ? 3 : 4;
    if (bytes > MAX_SOURCE_BYTES) return false;
    if (point > 0xffff) i++;
  }
  return true;
}

export function checkModelSourceSize(source: string): WorkerCallError | null {
  if (fitsModelSourceBudget(source)) return null;
  const message = "Model source exceeds the 4 MiB UTF-8 limit. Reduce the source size and try again.";
  return new WorkerCallError({
    message, error_kind: "budget_exceeded", gate_failures: [], head: null,
    diagnostics: [{ code: "budget_exceeded", severity: "error", message,
      line: null, column: null, byte_span: null, hint: null }],
  });
}

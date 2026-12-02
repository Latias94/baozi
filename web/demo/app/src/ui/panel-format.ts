export function fmtInt(n: number): string {
  return n.toLocaleString("en-US");
}

export function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
}

export function escapeHtml(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

export function fillTextSlots(root: HTMLElement, selector: string, values: readonly string[]): void {
  root.querySelectorAll<HTMLElement>(selector).forEach((slot, index) => {
    slot.textContent = values[index] ?? "";
  });
}

export function isCameraResetShortcut(
  key: string,
  target: { tagName?: string; isContentEditable?: boolean } | null,
): boolean {
  return (key === "r" || key === "R") && !target?.isContentEditable
    && !["TEXTAREA", "INPUT", "SELECT"].includes(target?.tagName ?? "");
}

const supported = ["session", "preview", "preview-csg"];

export function requestedFlavors() {
  const selection = process.env.BAOZI_WASM_FLAVORS;
  if (selection === undefined) return supported;
  const flavors = selection.split(",").map((name) => name.trim());
  for (const flavor of flavors) {
    if (!supported.includes(flavor)) {
      throw new Error(`Unknown BAOZI_WASM_FLAVORS entry ${JSON.stringify(flavor)}. Choose from ${supported.join(", ")}.`);
    }
  }
  return [...new Set(flavors)];
}

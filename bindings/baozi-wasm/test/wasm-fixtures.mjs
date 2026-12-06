export function startupModule({ trap = false } = {}) {
  const name = new TextEncoder().encode("__wbindgen_start");
  const body = [0, ...(trap ? [0] : []), 0x0b]; // No locals, optional unreachable, end.
  return new WebAssembly.Module(Uint8Array.of(
    0, 97, 115, 109, 1, 0, 0, 0,
    1, 4, 1, 0x60, 0, 0, // One function type with no parameters or results.
    3, 2, 1, 0, // One function of type 0.
    7, name.length + 4, 1, name.length, ...name, 0, 0, // Export function 0.
    10, body.length + 2, 1, body.length, ...body,
  ));
}

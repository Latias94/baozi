export const png = Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10);
export const render = [];

export default function init() {}

export class WasmWorkbench {
  apply_bzi() {
    return JSON.stringify({ genesis: false });
  }

  take_preview_glb() {
    return new Uint8Array();
  }

  render_bzi_preview_png(options) {
    render.push(options);
  }

  take_preview_png() {
    return png.slice();
  }
}

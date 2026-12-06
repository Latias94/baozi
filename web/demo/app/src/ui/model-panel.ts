import { BZI_PRESETS, type BziPresetId } from "../bzi-presets.ts";
import type { BziDiagnostic, BziParam, CheckBzi, HeadToken } from "../worker/protocol.ts";

export interface ModelPanelState {
  source: string;
  validation: CheckBzi | null;
  params: readonly BziParam[];
  diagnostics: readonly BziDiagnostic[];
  head: HeadToken | null;
  recipeDigest: string | null;
  status: string;
  canUndo: boolean;
  canRedo: boolean;
  historyTruncated: boolean;
  preset: BziPresetId | null;
  busy: boolean;
  canRenderPng?: boolean;
  canEditParams?: boolean;
}

export interface ModelPanelCallbacks {
  onInput(source: string): void;
  onBuild(): void;
  onFormat(): void;
  onUndo(): void;
  onRedo(): void;
  onPng(): void;
  onSelect(id: BziPresetId): void;
  onParam(name: string, valueJson: string): void;
}

type ParamType = Pick<BziParam, "kind" | "unit">;

function shiftDecimal(value: string, places: number): number {
  const [mantissa, exponent = "0"] = value.toLowerCase().split("e");
  return Number(`${mantissa}e${Number(exponent) + places}`);
}

export function bziDisplayUnits(param: ParamType, useMillimeters = true) {
  if (param.unit === "m" && useMillimeters) {
    return {
      badge: "mm",
      toDisplay: (meters: number) => shiftDecimal(String(meters), 3),
      toCanonical: (millimeters: number) => shiftDecimal(String(millimeters), -3),
    };
  }
  const badge = param.unit === "m" ? "m" : param.unit === "deg" ? "°"
    : param.kind === "int" || param.kind === "uint" ? "count" : "";
  return { badge, toDisplay: (value: number) => value, toCanonical: (value: number) => value };
}

export function bziParamValueJson(param: ParamType, input: string | boolean, useMillimeters = true): string | null {
  if (param.kind === "bool") return typeof input === "boolean" ? JSON.stringify(input) : null;
  if (typeof input !== "string") return null;
  if (param.kind === "string") return JSON.stringify(input);
  const text = input.trim();
  if (param.kind === "int" || param.kind === "uint") {
    if (!/^[+-]?\d+$/.test(text)) return null;
    const integer = BigInt(text);
    if (param.kind === "uint") {
      if (integer < 0n || integer > 18446744073709551615n) return null;
    } else if (integer < -9223372036854775808n || integer > 9223372036854775807n) {
      return null;
    }
    return integer.toString();
  }
  if (!/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(text)) return null;
  const value = param.unit === "m" && useMillimeters ? shiftDecimal(text, -3) : Number(text);
  if (!Number.isFinite(value)) return null;
  const token = String(value);
  return /[.e]/.test(token) ? token : `${token}.0`;
}

/** Map a byte range in the worker's source to UTF-16 offsets in textarea.value. */
export function utf8SpanToTextareaSelection(
  source: string,
  span: readonly [number, number],
): [number, number] {
  const start = Math.max(0, span[0]);
  const end = Math.max(start, span[1]);
  let selectionStart: number | undefined;
  let byteOffset = 0;
  let textareaOffset = 0;
  for (let offset = 0; offset < source.length;) {
    const point = source.codePointAt(offset)!;
    const crlf = point === 13 && source.charCodeAt(offset + 1) === 10;
    const codeUnits = point > 0xffff ? 2 : 1;
    const byteWidth = point > 0xffff ? 4 : point > 0x7ff ? 3 : point > 0x7f || crlf ? 2 : 1;
    const nextByte = byteOffset + byteWidth;
    const nextOffset = textareaOffset + codeUnits;
    if (selectionStart === undefined && start < nextByte) selectionStart = textareaOffset;
    if (end <= nextByte) {
      const left = selectionStart ?? nextOffset;
      return [left, start === end ? left : end === byteOffset ? textareaOffset : nextOffset];
    }
    offset += crlf ? 2 : codeUnits;
    byteOffset = nextByte;
    textareaOffset = nextOffset;
  }
  return [selectionStart ?? textareaOffset, textareaOffset];
}

function element<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text?: string) {
  const node = document.createElement(tag);
  node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function action(text: string, handler: () => void, primary = false): HTMLButtonElement {
  const button = element("button", primary ? "model-action model-action-primary" : "model-action", text);
  button.type = "button";
  button.addEventListener("click", handler);
  return button;
}

function textareaSource(source: string): string {
  return source.replace(/\r\n?/g, "\n");
}

function updateEditor(editor: HTMLTextAreaElement, source: string): void {
  const value = textareaSource(source);
  if (editor.value === value) return;
  const { selectionStart, selectionEnd, selectionDirection, scrollTop, scrollLeft } = editor;
  editor.value = value;
  if (document.activeElement === editor) {
    editor.setSelectionRange(selectionStart, selectionEnd, selectionDirection);
    editor.scrollTop = scrollTop;
    editor.scrollLeft = scrollLeft;
  }
}

function diagnosticItem(diagnostic: BziDiagnostic, source: string, editor: HTMLTextAreaElement): HTMLLIElement {
  const item = element("li", "model-diagnostic");
  const location = diagnostic.line == null ? "" : ` · ${diagnostic.line}:${diagnostic.column ?? 1}`;
  const title = element("span", "model-diagnostic-title", `${diagnostic.severity} · ${diagnostic.code}${location}`);
  const message = element("span", "model-diagnostic-message", diagnostic.message);
  const span = diagnostic.byte_span;
  if (span != null) {
    const jump = element("button", "model-diagnostic-link");
    jump.type = "button";
    jump.append(title, message);
    jump.addEventListener("click", () => {
      if (editor.value !== textareaSource(source)) return;
      const [start, end] = utf8SpanToTextareaSelection(source, span);
      editor.focus();
      editor.setSelectionRange(start, end);
    });
    item.append(jump);
  } else {
    item.append(title, message);
  }
  if (diagnostic.hint) item.append(element("span", "model-diagnostic-hint", diagnostic.hint));
  item.dataset.severity = diagnostic.severity;
  return item;
}

function parameterControl(param: BziParam, type: HTMLInputElement["type"], onParam: ModelPanelCallbacks["onParam"]) {
  const row = element("label", "model-param");
  const name = element("span", "model-param-name", param.name);
  const badge = element("span", "model-unit pill");
  const input = element("input", "model-param-input");
  const output = element("span", "model-param-value");
  input.type = type;
  input.autocomplete = "off";
  input.setAttribute("aria-label", param.name);
  if (type === "checkbox") input.setAttribute("role", "switch");
  row.dataset.control = type;
  row.append(name, badge, input, output);
  let useMillimeters = true;
  let rangeEdited = false;

  input.addEventListener(type === "range" ? "input" : "change", () => {
    const valueJson = bziParamValueJson(param, type === "checkbox" ? input.checked : input.value, useMillimeters);
    if (valueJson === null) return;
    if (type === "range") {
      rangeEdited = true;
      output.textContent = input.value;
    }
    onParam(param.name, valueJson);
  });

  function update(next: BziParam, value: BziParam["effective_json"], canEdit: boolean, busy: boolean): void {
    param = next;
    const values = [param.min, param.max, value];
    useMillimeters = values.every((number) => typeof number !== "number"
      || Number.isFinite(shiftDecimal(String(number), 3)));
    const units = bziDisplayUnits(param, useMillimeters);
    badge.textContent = units.badge;
    badge.hidden = !units.badge;
    input.disabled = !canEdit || value === null;
    if (type === "range" || type === "number") {
      input.min = typeof param.min === "number" ? String(units.toDisplay(param.min)) : "";
      input.max = typeof param.max === "number" ? String(units.toDisplay(param.max)) : "";
      input.step = param.kind === "int" || param.kind === "uint" ? "1" : "any";
    }
    if (type === "text" && (param.kind === "int" || param.kind === "uint")) {
      input.title = `Range: ${param.min ?? "unbounded"} to ${param.max ?? "unbounded"}`;
    }
    if (busy && canEdit && (rangeEdited || document.activeElement === input)) return;
    rangeEdited = false;
    if (typeof value === "boolean") input.checked = value;
    const text = typeof value === "number" ? String(units.toDisplay(value)) : String(value ?? "");
    if (type !== "checkbox" && input.value !== text) input.value = text;
    output.textContent = type === "range" ? input.value : "";
  }

  return { row, type, kind: param.kind, update };
}

export function bziParamInputType(param: BziParam, value: BziParam["effective_json"]): string {
  if (param.kind === "bool") return "checkbox";
  if (param.kind === "string" || typeof value === "string") return "text";
  if (param.kind === "int" || param.kind === "uint") {
    if ([param.min, param.max, value].some((number) => number !== null && !Number.isSafeInteger(number))) {
      return "text";
    }
    return "number";
  }
  return typeof param.min === "number" && typeof param.max === "number" && param.min < param.max ? "range" : "number";
}

export function createModelPanel(callbacks: ModelPanelCallbacks) {
  const root = element("section", "panel-card model-panel");
  root.setAttribute("aria-label", ".bzi 1 studio");
  const selectLabel = element("label", "model-preset");
  const select = element("select", "model-preset-select");
  const placeholder = element("option", "", "Choose a preset");
  placeholder.value = "";
  placeholder.disabled = true;
  select.append(placeholder);
  for (const preset of BZI_PRESETS) {
    const option = element("option", "", preset.label);
    option.value = preset.id;
    select.append(option);
  }
  select.addEventListener("change", () => {
    const preset = BZI_PRESETS.find(({ id }) => id === select.value);
    if (preset) callbacks.onSelect(preset.id);
  });
  selectLabel.append(element("span", "", "Preset"), select);

  const toolbar = element("div", "model-toolbar");
  const build = action("Build", () => callbacks.onBuild(), true);
  const format = action("Format", () => callbacks.onFormat());
  const undo = action("Undo", () => callbacks.onUndo());
  const redo = action("Redo", () => callbacks.onRedo());
  const png = action("Clay PNG", () => callbacks.onPng());
  toolbar.append(build, format, undo, redo, png);

  const editorLabel = element("label", "model-source");
  const editor = element("textarea", "model-editor");
  editor.wrap = "off";
  editor.spellcheck = false;
  editor.setAttribute("autocapitalize", "off");
  editor.addEventListener("input", () => callbacks.onInput(editor.value));
  editorLabel.append(element("span", "model-heading", ".bzi 1 source"), editor);

  const statusRow = element("div", "model-status-row");
  const validation = element("span", "pill model-validation");
  validation.setAttribute("role", "status");
  const revision = element("span", "model-revision");
  const status = element("div", "model-status");
  status.setAttribute("role", "status");
  statusRow.append(validation, revision);
  const diagnostics = element("ul", "model-diagnostics");
  const parameters = element("section", "model-parameters");
  const parameterList = element("div", "model-param-list");
  parameters.append(element("h3", "", "Parameters"), parameterList);
  root.append(selectLabel, toolbar, editorLabel, statusRow, status, diagnostics, parameters);

  let previousSource: string | undefined;
  let previousDiagnostics: readonly BziDiagnostic[] | undefined;
  let controls = new Map<string, ReturnType<typeof parameterControl>>();
  return {
    element: root,
    update(state: ModelPanelState): void {
      updateEditor(editor, state.source);
      select.value = state.preset ?? "";
      select.disabled = state.busy;
      const hasSource = state.source.trim().length > 0;
      build.disabled = format.disabled = state.busy || !hasSource;
      undo.disabled = state.busy || !state.canUndo;
      redo.disabled = state.busy || !state.canRedo;
      png.disabled = state.busy || !(state.canRenderPng ?? state.head?.recipe_rev != null);
      const validationText = state.validation ? (state.validation.passed ? "Valid" : "Invalid")
        : hasSource ? "Awaiting validation" : "No source";
      if (validation.textContent !== validationText) validation.textContent = validationText;
      validation.dataset.result = state.validation ? (state.validation.passed ? "passed" : "failed") : "pending";
      const digest = state.recipeDigest;
      const revisionText = state.head ? `seq #${state.head.commit_seq}${digest ? ` · ${digest.slice(0, 12)}` : ""}` : "";
      if (revision.textContent !== revisionText) revision.textContent = revisionText;
      revision.title = digest ?? "";
      revision.hidden = !state.head;
      const statusText = state.status || (state.historyTruncated ? "Earlier undo history was discarded." : "");
      if (status.textContent !== statusText) status.textContent = statusText;
      if (previousDiagnostics !== state.diagnostics || previousSource !== state.source) {
        diagnostics.replaceChildren(...state.diagnostics.map((entry) => diagnosticItem(entry, state.source, editor)));
        diagnostics.hidden = state.diagnostics.length === 0;
        previousDiagnostics = state.diagnostics;
        previousSource = state.source;
      }

      const nextControls = new Map<string, ReturnType<typeof parameterControl>>();
      for (const param of state.params) {
        const value = param.effective_json ?? param.override_json ?? param.default_json;
        const type = bziParamInputType(param, value);
        const existing = controls.get(param.name);
        const control = existing?.type === type && existing.kind === param.kind
          ? existing : parameterControl(param, type, callbacks.onParam);
        control.update(param, value, state.canEditParams ?? true, state.busy);
        nextControls.set(param.name, control);
      }
      controls = nextControls;
      const rows = Array.from(controls.values(), ({ row }) => row);
      if (rows.length !== parameterList.children.length || rows.some((row, index) => row !== parameterList.children[index])) {
        parameterList.replaceChildren(...rows);
      }
      parameters.hidden = rows.length === 0;
    },
  };
}

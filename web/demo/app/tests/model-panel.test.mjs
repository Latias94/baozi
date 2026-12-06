import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { BZI_PRESETS, readBziPreset } from "../src/bzi-presets.ts";
import {
  bziDisplayUnits,
  bziParamValueJson,
  createModelPanel,
  utf8SpanToTextareaSelection,
} from "../src/ui/model-panel.ts";

test("BZI diagnostic spans become textarea selections", () => {
  assert.deepEqual(utf8SpanToTextareaSelection("abc def", [4, 7]), [4, 7]);
  assert.deepEqual(utf8SpanToTextareaSelection("\uFEFFabc", [3, 6]), [1, 4]);
  assert.deepEqual(utf8SpanToTextareaSelection("a中😀b", [1, 4]), [1, 2]);
  assert.deepEqual(utf8SpanToTextareaSelection("a中😀b", [4, 8]), [2, 4]);
  assert.deepEqual(utf8SpanToTextareaSelection("a中😀b", [5, 7]), [2, 4]);
  assert.deepEqual(utf8SpanToTextareaSelection("a中😀b", [8, 8]), [4, 4]);
  assert.deepEqual(utf8SpanToTextareaSelection("a中😀b", [99, 100]), [5, 5]);
});

test("textarea line-ending normalization preserves source byte positions", () => {
  const source = "\uFEFFa\r\n中😀\rb\n";
  const textareaValue = "\uFEFFa\n中😀\nb\n";
  const selected = (span) => textareaValue.slice(...utf8SpanToTextareaSelection(source, span));
  assert.equal(selected([4, 6]), "\n");
  assert.equal(selected([6, 13]), "中😀");
  assert.equal(selected([13, 15]), "\nb");
  assert.deepEqual(utf8SpanToTextareaSelection(source, [16, 16]), [9, 9]);
});

test("length values and bounds display in millimeters and round-trip as meters", () => {
  const units = bziDisplayUnits({ unit: "m", kind: "length" });
  assert.equal(units.badge, "mm");
  assert.equal(units.toDisplay(0.0029), 2.9);
  assert.equal(units.toDisplay(1.25), 1250);
  assert.equal(units.toCanonical(2.9), 0.0029);
  assert.equal(units.toCanonical(-0.04), -0.00004);
  assert.equal(units.toCanonical(units.toDisplay(1.2345678901234567)), 1.2345678901234567);
});

test("angles stay in degrees and scalar types keep their canonical values", () => {
  for (const [kind, unit, badge] of [["angle", "deg", "°"], ["uint", null, "count"], ["float", null, ""]]) {
    const units = bziDisplayUnits({ unit, kind });
    assert.equal(units.badge, badge);
    assert.equal(units.toDisplay(12), 12);
    assert.equal(units.toCanonical(12), 12);
  }
  assert.equal(bziDisplayUnits({ unit: null, kind: "bool" }).badge, "");
  assert.equal(bziDisplayUnits({ unit: null, kind: "string" }).badge, "");
});

test("override JSON preserves the value kind and full-width integer digits", () => {
  assert.equal(bziParamValueJson({ kind: "length", unit: "m" }, "1000"), "1.0");
  assert.equal(bziParamValueJson({ kind: "length", unit: "m" }, "2.9"), "0.0029");
  assert.equal(bziParamValueJson({ kind: "angle", unit: "deg" }, "90"), "90.0");
  assert.equal(bziParamValueJson({ kind: "float", unit: null }, "1e30"), "1e+30");
  assert.equal(bziParamValueJson({ kind: "uint", unit: null }, "18446744073709551615"), "18446744073709551615");
  assert.equal(bziParamValueJson({ kind: "int", unit: null }, "-9223372036854775808"), "-9223372036854775808");
  assert.equal(bziParamValueJson({ kind: "bool", unit: null }, false), "false");
  assert.equal(bziParamValueJson({ kind: "string", unit: null }, 'a"b'), '"a\\"b"');
  assert.equal(bziParamValueJson({ kind: "uint", unit: null }, "-1"), null);
  assert.equal(bziParamValueJson({ kind: "uint", unit: null }, "18446744073709551616"), null);
  assert.equal(bziParamValueJson({ kind: "int", unit: null }, "5.2"), null);
  assert.equal(bziParamValueJson({ kind: "float", unit: null }, ""), null);
});

test("each preset resolves to its shared .bzi source on disk", () => {
  const expected = new Map([
    ["bolted-flange", [/\bdifference\b/, /\bfor\b/, /\bif\s+has_keyway\b/]],
    ["windmill", [/\brevolve\b/, /\bplace_on_top\b/, /\bspin\b/]],
    ["trig-arch", [/\bsin\b/, /\bcos\b/, /\bsqrt\b/, /\batan2\b/, /\bfor\b/, /\bassert\b/]],
  ]);
  assert.deepEqual(BZI_PRESETS.map(({ id }) => id), [...expected.keys()]);
  for (const { id, label, file } of BZI_PRESETS) {
    assert.ok(label);
    assert.equal(file, `${id}.bzi`);
    const source = readBziPreset(id, readFileSync);
    assert.equal(source, readFileSync(new URL(`../src/presets/${file}`, import.meta.url), "utf8"));
    assert.match(source, /^bzi 1\b/);
    for (const feature of expected.get(id)) assert.match(source, feature);
  }
});

test("panel updates keep the editor selection and route input, diagnostic jumps, and slider changes", (t) => {
  const previousDocument = globalThis.document;
  globalThis.document = { activeElement: null, createElement: (tag) => new Element(tag) };
  t.after(() => {
    if (previousDocument === undefined) delete globalThis.document;
    else globalThis.document = previousDocument;
  });
  const calls = [];
  const panel = createModelPanel({
    onInput: (source) => calls.push(["input", source]),
    onBuild: () => calls.push(["build"]),
    onFormat() {},
    onUndo() {},
    onRedo() {},
    onPng() {},
    onSelect: (id) => calls.push(["preset", id]),
    onParam: (name, value) => calls.push(["param", name, value]),
  });
  const state = {
    source: "bzi 1\r\n😀",
    validation: null,
    params: [
      { name: "radius", kind: "length", unit: "m", min: 0.01, max: 0.05,
        default_json: 0.02, override_json: null, effective_json: 0.02 },
      { name: "bolt_count", kind: "uint", unit: null, min: 3, max: 16,
        default_json: 8, override_json: null, effective_json: 8 },
    ],
    diagnostics: [{ code: "parse", severity: "error", message: "Unexpected emoji", byte_span: [7, 11] }],
    head: { commit_seq: 3, recipe_rev: "revision" },
    recipeDigest: "0123456789abcdeffedcba9876543210",
    status: "",
    canUndo: false,
    canRedo: false,
    preset: null,
    busy: false,
  };
  panel.update(state);

  const editor = panel.element.find((el) => el.tag === "textarea");
  const diagnostic = panel.element.find((el) => el.className === "model-diagnostic-link");
  const revision = panel.element.find((el) => el.className === "model-revision");
  assert.equal(revision.textContent, "seq #3 · 0123456789ab");
  assert.equal(revision.title, state.recipeDigest);
  assert.equal(panel.element.find((el) => el.textContent === "Clay PNG").disabled, false);
  editor.value = "bzi 1\n😀!";
  editor.dispatchEvent(new Event("input"));
  assert.deepEqual(calls, [["input", "bzi 1\n😀!"]]);
  diagnostic.dispatchEvent(new Event("click"));
  assert.equal(document.activeElement, null);
  panel.update(state);
  diagnostic.dispatchEvent(new Event("click"));
  assert.equal(document.activeElement, editor);
  assert.equal(editor.value.slice(editor.selectionStart, editor.selectionEnd), "😀");
  const writes = editor.valueWrites;
  panel.update({ ...state, status: "Checking source…" });
  assert.equal(panel.element.find((el) => el.tag === "textarea"), editor);
  assert.equal(document.activeElement, editor);
  assert.equal(editor.valueWrites, writes);
  assert.deepEqual([editor.selectionStart, editor.selectionEnd], [6, 8]);

  const select = panel.element.find((el) => el.tag === "select");
  select.value = "windmill";
  select.dispatchEvent(new Event("change"));
  panel.element.find((el) => el.tag === "button" && el.textContent === "Build").dispatchEvent(new Event("click"));
  const slider = panel.element.find((el) => el.type === "range");
  assert.deepEqual([slider.min, slider.max, slider.value], ["10", "50", "20"]);
  slider.value = "32";
  slider.dispatchEvent(new Event("input"));
  panel.update({ ...state, busy: true });
  assert.equal(panel.element.find((el) => el.type === "range"), slider);
  assert.equal(slider.disabled, false);
  assert.equal(slider.value, "32");
  slider.value = "40";
  slider.dispatchEvent(new Event("input"));
  const stepper = panel.element.find((el) => el.type === "number");
  assert.deepEqual([stepper.min, stepper.max, stepper.step, stepper.value], ["3", "16", "1", "8"]);
  stepper.value = "9";
  stepper.dispatchEvent(new Event("change"));
  assert.deepEqual(calls.slice(1), [["preset", "windmill"], ["build"],
    ["param", "radius", "0.032"], ["param", "radius", "0.04"], ["param", "bolt_count", "9"]]);
});

class Element extends EventTarget {
  children = [];
  dataset = {};
  valueWrites = 0;
  #value = "";

  constructor(tag) {
    super();
    this.tag = tag;
  }

  get value() { return this.#value; }

  set value(value) {
    this.#value = value;
    this.valueWrites++;
  }

  setAttribute() {}

  append(...children) { this.children.push(...children); }

  replaceChildren(...children) { this.children = children; }

  find(predicate) {
    if (predicate(this)) return this;
    for (const child of this.children) {
      const match = child.find(predicate);
      if (match) return match;
    }
  }

  focus() { document.activeElement = this; }

  setSelectionRange(start, end, direction) {
    this.selectionStart = start;
    this.selectionEnd = end;
    this.selectionDirection = direction;
  }
}

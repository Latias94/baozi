import assert from "node:assert/strict";
import { test } from "node:test";
import { AnimationDock } from "../src/ui/animation-dock.ts";

class Element extends EventTarget {
  children = [];
  textContent = "";

  constructor(tagName) {
    super();
    this.tagName = tagName;
  }

  set innerHTML(_value) {
    assert.fail("Animation controls must not parse HTML");
  }

  append(...children) {
    this.children.push(...children);
  }

  replaceChildren(...children) {
    this.children = children;
  }
}

test("clip and morph names are literal text, and the warning follows the active clip", (t) => {
  const elements = Object.fromEntries([
    "anim-dock", "anim-play-btn", "anim-clip-select", "anim-scrubber", "anim-time",
    "anim-preview-hint", "morph-row",
  ].map((id) => [id, new Element(id)]));
  elements["anim-dock"].querySelector = () => new Element("div");
  globalThis.document = {
    getElementById: (id) => elements[id],
    createElement: (tagName) => new Element(tagName),
  };
  globalThis.Option = class extends Element {
    constructor(label, value) {
      super("option");
      this.textContent = label;
      this.value = value;
    }
  };
  t.after(() => {
    delete globalThis.document;
    delete globalThis.Option;
  });

  const calls = [];
  const dock = new AnimationDock({
    setPlaying: () => {},
    selectClip: (index) => calls.push(["clip", index]),
    setMorphWeight: (index, weight) => calls.push(["morph", index, weight]),
  });
  const name = `<em>Walk & "Run"</em>`;
  dock.configure({
    clips: [
      { name, duration: 4, unsupportedPointerTracks: 1 },
      { name: "Idle", duration: 1, unsupportedPointerTracks: 0 },
    ],
    morphs: [{ name, weight: 0.2 }],
  });

  const clips = elements["anim-clip-select"];
  assert.deepEqual(clips.children.map(({ tagName, textContent, value }) => [tagName, textContent, value]), [
    ["option", `${name} (4.0s)`, "0"],
    ["option", "Idle (1.0s)", "1"],
  ]);
  const [label] = elements["morph-row"].children;
  assert.equal(label.tagName, "label");
  assert.deepEqual(label.children.map(({ tagName }) => tagName), ["span", "input"]);
  assert.equal(label.children[0].textContent, name);
  const input = label.children[1];
  assert.equal(input.valueAsNumber, 0.2);
  input.valueAsNumber = 0.7;
  input.dispatchEvent(new Event("input"));
  const hint = elements["anim-preview-hint"];
  assert.equal(hint.hidden, false);
  assert.match(hint.textContent, /1 pointer track.*not previewed/i);
  clips.value = "1";
  clips.dispatchEvent(new Event("change"));
  assert.equal(hint.hidden, true);
  assert.deepEqual(calls, [["morph", 0, 0.7], ["clip", 1]]);
});

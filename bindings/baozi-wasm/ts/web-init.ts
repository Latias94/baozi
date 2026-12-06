import { BaoziError } from "./index.js";

// The web and workerd entry points use the same generated web glue in each realm.
let state:
  | { status: "idle" }
  | { status: "sync" }
  | { status: "async" | "ready"; promise: Promise<void> } = { status: "idle" };

function inProgress(): BaoziError {
  return new BaoziError("internal", "wasm.initialization_in_progress", "Baozi WebAssembly initialization is already in progress.");
}

/** @internal */
export function initializeAsync<T>(input: T | Promise<T>, load: (source: T) => Promise<unknown>): Promise<void> {
  if (state.status !== "idle") {
    void Promise.resolve(input).catch(() => {});
    return state.status === "sync" ? Promise.reject(inProgress()) : state.promise;
  }
  // Resolve the input after claiming initialization, since a thenable can reenter the API.
  const promise = Promise.resolve()
    .then(() => input)
    .then(load)
    .then(() => { state = { status: "ready", promise }; })
    .catch((cause: unknown) => {
      state = { status: "idle" };
      throw new BaoziError("internal", "wasm.initialization", "Could not initialize Baozi WebAssembly.", [], { cause });
    });
  state = { status: "async", promise };
  return promise;
}

/** @internal */
export function initializeSync(start: () => void): void {
  if (state.status === "ready") return;
  if (state.status !== "idle") throw inProgress();
  state = { status: "sync" };
  try {
    start();
    state = { status: "ready", promise: Promise.resolve() };
  } catch (error) {
    state = { status: "idle" };
    throw error;
  }
}

/** @internal */
export function requireWebInitialized(operation: string, instruction: string): void {
  if (state.status !== "ready") {
    throw new BaoziError("internal", "wasm.uninitialized", `${instruction} before ${operation}().`);
  }
}

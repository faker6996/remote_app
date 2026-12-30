import { invoke } from "@tauri-apps/api/core";

// Mirrors InputEvent in crates/rd-core/src/domain/models.rs
type MouseButton = "Left" | "Right" | "Middle" | "X1" | "X2";
type InputEvent =
  | { MouseMove: { x: number; y: number } }
  | { MouseButton: { button: MouseButton; pressed: boolean } }
  | { MouseScroll: { delta_x: number; delta_y: number } }
  | { KeyPress: { key: number; pressed: boolean } };

const MOUSE_BUTTONS: MouseButton[] = ["Left", "Middle", "Right", "X1", "X2"]; // by MouseEvent.button

// KeyboardEvent.code (physical position) to Linux evdev code. The host maps it to its own system,
// see crates/rd-platform/src/input_injection/keymap.rs
const KEY_CODES: Record<string, number> = {
  Escape: 1, Digit1: 2, Digit2: 3, Digit3: 4, Digit4: 5, Digit5: 6, Digit6: 7, Digit7: 8, Digit8: 9, Digit9: 10,
  Digit0: 11, Minus: 12, Equal: 13, Backspace: 14, Tab: 15, KeyQ: 16, KeyW: 17, KeyE: 18, KeyR: 19, KeyT: 20,
  KeyY: 21, KeyU: 22, KeyI: 23, KeyO: 24, KeyP: 25, BracketLeft: 26, BracketRight: 27, Enter: 28, ControlLeft: 29,
  KeyA: 30, KeyS: 31, KeyD: 32, KeyF: 33, KeyG: 34, KeyH: 35, KeyJ: 36, KeyK: 37, KeyL: 38, Semicolon: 39,
  Quote: 40, Backquote: 41, ShiftLeft: 42, Backslash: 43, KeyZ: 44, KeyX: 45, KeyC: 46, KeyV: 47, KeyB: 48,
  KeyN: 49, KeyM: 50, Comma: 51, Period: 52, Slash: 53, ShiftRight: 54, NumpadMultiply: 55, AltLeft: 56, Space: 57,
  CapsLock: 58, F1: 59, F2: 60, F3: 61, F4: 62, F5: 63, F6: 64, F7: 65, F8: 66, F9: 67, F10: 68, NumLock: 69,
  ScrollLock: 70, Numpad7: 71, Numpad8: 72, Numpad9: 73, NumpadSubtract: 74, Numpad4: 75, Numpad5: 76, Numpad6: 77,
  NumpadAdd: 78, Numpad1: 79, Numpad2: 80, Numpad3: 81, Numpad0: 82, NumpadDecimal: 83, IntlBackslash: 86, F11: 87,
  F12: 88, IntlRo: 89, NumpadEnter: 96, ControlRight: 97, NumpadDivide: 98, PrintScreen: 99, AltRight: 100,
  Home: 102, ArrowUp: 103, PageUp: 104, ArrowLeft: 105, ArrowRight: 106, End: 107, ArrowDown: 108, PageDown: 109,
  Insert: 110, Delete: 111, NumpadEqual: 117, Pause: 119, NumpadComma: 121, IntlYen: 124, MetaLeft: 125,
  MetaRight: 126, ContextMenu: 127,
  OSLeft: 125, OSRight: 126, // WebKitGTK still uses these old names for Meta
};

const IS_MAC = navigator.platform.startsWith("Mac");
const isModifier = (code: string) => /^(Shift|Control|Alt|Meta|OS)/.test(code);

/** Shortcuts that this computer would act on itself */
export const SHORTCUTS: { label: string; keys: string[] }[] = [
  { label: "Ctrl + Alt + Delete", keys: ["ControlLeft", "AltLeft", "Delete"] },
  { label: "Alt + Tab", keys: ["AltLeft", "Tab"] },
  { label: "Alt + F4", keys: ["AltLeft", "F4"] },
  { label: "Windows / Command key", keys: ["MetaLeft"] },
];

export async function sendShortcut(keys: string[]) {
  const send = (code: string, pressed: boolean) =>
    invoke("send_input", { event: { KeyPress: { key: KEY_CODES[code], pressed } } satisfies InputEvent });
  for (const code of keys) await send(code, true);
  for (const code of [...keys].reverse()) await send(code, false);
}

/** Called with the pixel of the remote screen that the local pointer is on */
type OnMove = (x: number, y: number) => void;

/**
 * Forward mouse and keyboard events on `canvas` to the remote host until the returned function is called.
 * `forwardHover` tells whether to send moves while no button is pressed.
 */
export function attachRemoteInput(canvas: HTMLCanvasElement, forwardHover: () => boolean, onMove: OnMove): () => void {
  // Events go out one at a time, so they arrive in order. While one is on its way, moves and
  // scrolls that follow each other are merged.
  let queue: InputEvent[] = [];
  let sending = false;
  const flush = async () => {
    sending = true;
    for (let event = queue.shift(); event; event = queue.shift()) {
      try {
        await invoke("send_input", { event });
      } catch (error) {
        console.error("Send input error:", error);
      }
    }
    sending = false;
  };
  const send = (event: InputEvent) => {
    const last = queue[queue.length - 1];
    if (last && "MouseMove" in last && "MouseMove" in event) {
      last.MouseMove = event.MouseMove;
    } else if (last && "MouseScroll" in last && "MouseScroll" in event) {
      last.MouseScroll.delta_x += event.MouseScroll.delta_x;
      last.MouseScroll.delta_y += event.MouseScroll.delta_y;
    } else {
      queue.push(event);
    }
    if (!sending) flush();
  };

  const heldKeys = new Map<string, number>();
  const heldButtons = new Set<MouseButton>();
  let position = { x: -1, y: -1 };

  const moveTo = (e: MouseEvent) => {
    const rect = canvas.getBoundingClientRect();
    const scale = (offset: number, shown: number, actual: number) =>
      Math.max(0, Math.min(actual - 1, Math.floor((offset * actual) / shown)));
    const x = scale(e.clientX - rect.left, rect.width, canvas.width);
    const y = scale(e.clientY - rect.top, rect.height, canvas.height);
    if (x === position.x && y === position.y) return;
    position = { x, y };
    send({ MouseMove: { x, y } });
    onMove(x, y);
  };
  const pressKey = (key: number, pressed: boolean) => send({ KeyPress: { key, pressed } });
  const releaseKeys = (matches: (code: string) => boolean) => {
    for (const [code, key] of [...heldKeys]) {
      if (!matches(code)) continue;
      heldKeys.delete(code);
      pressKey(key, false);
    }
  };
  const releaseAll = () => {
    releaseKeys(() => true);
    heldButtons.forEach((button) => send({ MouseButton: { button, pressed: false } }));
    heldButtons.clear();
  };

  const onMouseMove = (e: MouseEvent) => {
    // A drag goes on outside the canvas
    if (heldButtons.size > 0 || (e.target === canvas && forwardHover())) moveTo(e);
  };
  const onMouseDown = (e: MouseEvent) => {
    const button = MOUSE_BUTTONS[e.button];
    if (!button) return;
    e.preventDefault();
    canvas.focus();
    // The cursor may have been moved at the host, so always position it before a click
    position = { x: -1, y: -1 };
    moveTo(e);
    heldButtons.add(button);
    send({ MouseButton: { button, pressed: true } });
  };
  const onMouseUp = (e: MouseEvent) => {
    const button = MOUSE_BUTTONS[e.button];
    if (!button || !heldButtons.delete(button)) return;
    moveTo(e);
    send({ MouseButton: { button, pressed: false } });
  };
  const onWheel = (e: WheelEvent) => {
    e.preventDefault();
    // deltaX/Y differ between webviews; wheelDelta is 120 per notch in all of them, with opposite sign
    const { wheelDeltaX, wheelDeltaY } = e as WheelEvent & { wheelDeltaX: number; wheelDeltaY: number };
    if (!wheelDeltaX && !wheelDeltaY) return;
    moveTo(e);
    send({ MouseScroll: { delta_x: Math.round(-wheelDeltaX), delta_y: Math.round(-wheelDeltaY) } });
  };
  const onContextMenu = (e: Event) => e.preventDefault();

  const onKeyDown = (e: KeyboardEvent) => {
    const key = KEY_CODES[e.code];
    if (key === undefined) return;
    e.preventDefault();
    // macOS reports no key-up for keys pressed together with Cmd, and only one event per CapsLock press
    if (IS_MAC && (e.code === "CapsLock" || (e.metaKey && !isModifier(e.code)))) {
      pressKey(key, true);
      pressKey(key, false);
      return;
    }
    heldKeys.set(e.code, key);
    pressKey(key, true);
  };
  const onKeyUp = (e: KeyboardEvent) => {
    const key = KEY_CODES[e.code];
    if (key === undefined) return;
    e.preventDefault();
    if (IS_MAC && e.code === "CapsLock") {
      pressKey(key, true);
      pressKey(key, false);
    }
    // A key held before Cmd was pressed loses its key-up as well
    if (IS_MAC && e.code.startsWith("Meta")) releaseKeys((code) => !isModifier(code));
    if (heldKeys.delete(e.code)) pressKey(key, false);
  };

  // The host lets go of everything if it hears nothing for a while, so tell it that we are still here
  const keepAlive = setInterval(() => {
    if (heldKeys.size > 0 || heldButtons.size > 0) send({ MouseScroll: { delta_x: 0, delta_y: 0 } });
  }, 1000);

  const controller = new AbortController();
  const { signal } = controller;
  canvas.addEventListener("mousedown", onMouseDown, { signal });
  canvas.addEventListener("wheel", onWheel, { signal, passive: false });
  canvas.addEventListener("contextmenu", onContextMenu, { signal });
  canvas.addEventListener("keydown", onKeyDown, { signal });
  canvas.addEventListener("keyup", onKeyUp, { signal });
  // The key-up goes elsewhere once the canvas or the window loses focus
  canvas.addEventListener("blur", releaseAll, { signal });
  window.addEventListener("blur", releaseAll, { signal });
  window.addEventListener("mousemove", onMouseMove, { signal });
  window.addEventListener("mouseup", onMouseUp, { signal });
  canvas.focus();

  return () => {
    // The host releases held keys itself when the session ends
    controller.abort();
    clearInterval(keepAlive);
    queue = [];
  };
}

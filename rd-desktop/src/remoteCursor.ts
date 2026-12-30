import type { CursorShape } from "./backend";

/** While the pointer is moved from here, its echo from the other device is not worth showing */
const ECHO_TIME = 400;

/**
 * Shows the pointer of the remote device. While this user controls it, the local pointer just takes
 * its shape, so it moves without delay. When someone moves it at the remote device, a second
 * pointer shows where it is.
 */
export class RemoteCursor {
  private overlay = document.createElement("img");
  private shape: CursorShape | null = null;
  private image = "";
  private position: { x: number; y: number } | null = null;
  private sent = { x: -1, y: -1, time: 0 };
  private controlling = false;
  private resized = new ResizeObserver(() => this.place());

  constructor(private canvas: HTMLCanvasElement) {
    this.overlay.alt = "";
    this.overlay.hidden = true;
    Object.assign(this.overlay.style, { position: "absolute", left: "0", top: "0", maxWidth: "none", pointerEvents: "none" });
    canvas.parentElement?.append(this.overlay);
    this.resized.observe(canvas);
  }

  dispose() {
    this.resized.disconnect();
    this.overlay.remove();
    this.canvas.style.cursor = "";
  }

  setControlling(controlling: boolean) {
    this.controlling = controlling;
    this.applyShape();
  }

  setShape(shape: CursorShape) {
    this.shape = shape;
    this.image = shape.rgba.length > 0 ? toDataUrl(shape) : "";
    this.applyShape();
    this.place();
  }

  setPosition(x: number, y: number) {
    this.position = { x, y };
    this.place();
  }

  /** This user moved the remote pointer */
  movedHere(x: number, y: number) {
    this.sent = { x, y, time: performance.now() };
    this.overlay.hidden = true;
  }

  private applyShape() {
    if (!this.controlling || !this.shape) {
      this.canvas.style.cursor = "";
    } else if (this.image) {
      this.canvas.style.cursor = `url(${this.image}) ${this.shape.hot_x} ${this.shape.hot_y}, default`;
    } else {
      this.canvas.style.cursor = "none";
    }
    this.overlay.src = this.image;
  }

  private place() {
    const { canvas, overlay, position, sent, shape } = this;
    const movedHere = position && Math.abs(position.x - sent.x) <= 1 && Math.abs(position.y - sent.y) <= 1;
    const outside = !position || position.x < 0 || position.y < 0 || position.x >= canvas.width || position.y >= canvas.height;
    if (!shape || !this.image || outside || movedHere || performance.now() - sent.time < ECHO_TIME) {
      overlay.hidden = true;
      return;
    }
    const x = canvas.offsetLeft + ((position.x + 0.5) * canvas.offsetWidth) / canvas.width - shape.hot_x;
    const y = canvas.offsetTop + ((position.y + 0.5) * canvas.offsetHeight) / canvas.height - shape.hot_y;
    overlay.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
    overlay.hidden = false;
  }
}

function toDataUrl({ width, height, rgba }: CursorShape): string {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  canvas.getContext("2d")?.putImageData(new ImageData(new Uint8ClampedArray(rgba), width, height), 0, 0);
  return canvas.toDataURL();
}

/** A picture that did not change for this long deserves the better, slower scaling */
const STILL_AFTER = 120;

/**
 * Shows a canvas at another size than its own. Left to the webview, some leave out pixels, and with
 * them parts of the letters. So this draws a copy with exactly the pixels of the screen above it.
 */
export class SmoothView {
  private view = document.createElement("canvas");
  private frame = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private resized = new ResizeObserver(() => this.draw("high"));

  constructor(private canvas: HTMLCanvasElement) {
    this.view.hidden = true;
    this.view.setAttribute("aria-hidden", "true");
    Object.assign(this.view.style, { position: "absolute", maxWidth: "none", pointerEvents: "none" });
    canvas.parentElement?.append(this.view);
    this.resized.observe(canvas);
  }

  dispose() {
    cancelAnimationFrame(this.frame);
    clearTimeout(this.timer);
    this.resized.disconnect();
    this.view.remove();
  }

  /** The canvas has new content */
  update() {
    if (!this.frame) {
      this.frame = requestAnimationFrame(() => {
        this.frame = 0;
        this.draw("low");
      });
    }
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.draw("high"), STILL_AFTER);
  }

  private draw(quality: ImageSmoothingQuality) {
    const { canvas, view } = this;
    const ratio = window.devicePixelRatio;
    const [left, top, width, height] = [canvas.offsetLeft, canvas.offsetTop, canvas.offsetWidth, canvas.offsetHeight].map(
      (length) => Math.round(length * ratio),
    );
    view.hidden = !width || !height || (width === canvas.width && height === canvas.height);
    if (view.hidden) return;
    if (view.width !== width || view.height !== height) {
      view.width = width;
      view.height = height;
      Object.assign(view.style, { width: `${width / ratio}px`, height: `${height / ratio}px` });
    }
    Object.assign(view.style, { left: `${left / ratio}px`, top: `${top / ratio}px` });
    const context = view.getContext("2d", { alpha: false });
    if (!context) return;
    context.imageSmoothingQuality = quality;
    context.drawImage(canvas, 0, 0, width, height);
  }
}

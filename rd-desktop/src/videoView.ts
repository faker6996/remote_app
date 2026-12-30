import { invoke } from "@tauri-apps/api/core";

// Mirrors ScreenImage in src-tauri/src/images.rs
interface ScreenImage {
  sequence: number;
  x: number;
  y: number;
  width: number;
  height: number;
  full: boolean;
  jpeg_base64: string;
}

// WebCodecs is missing in some webviews, so it is looked up at runtime
const webCodecs = window as unknown as {
  VideoDecoder?: typeof VideoDecoder;
  EncodedVideoChunk: typeof EncodedVideoChunk;
};

/** Offsets of the NAL unit headers in an Annex B stream, up to the first picture */
function findHeaders(data: Uint8Array): number[] {
  const headers: number[] = [];
  for (let i = 0; i + 3 < data.length; i++) {
    if (data[i] !== 0 || data[i + 1] !== 0 || data[i + 2] !== 1) continue;
    headers.push(i + 3);
    const type = data[i + 3] & 0x1f;
    if (type >= 1 && type <= 5) break;
    i += 3;
  }
  return headers;
}

/** Draws the remote screen: JPEG frames and tiles, or an H.264 stream. */
export class VideoView {
  /** Pictures drawn since the owner last reset it */
  frames = 0;

  private decoder: VideoDecoder | null = null;
  private codec = "";
  private failed = false;
  private decodedAny = false;
  private lastErrorAt = -Infinity;
  /** Chunks fed since the last decoded picture, and when the first of them was */
  private waiting = 0;
  private waitingSince = 0;

  /** `onH264Failed` is called once when this computer cannot decode the stream. */
  constructor(private canvas: HTMLCanvasElement, private onH264Failed: (reason: string) => void) {}

  /** Start over, e.g. for a new session or after the user selects H.264 again */
  reset() {
    this.closeDecoder();
    this.failed = false;
    this.decodedAny = false;
    this.lastErrorAt = -Infinity;
  }

  /** Fetch and draw JPEG images until `signal` is aborted */
  async runImages(signal: AbortSignal) {
    let lastSequence = -1;
    while (!signal.aborted) {
      try {
        const images = await invoke<ScreenImage[]>("next_images");
        const decoded = await Promise.all(images.map((image) => this.decodeImage(image)));
        if (signal.aborted || images.length === 0) continue;
        images.forEach((image, i) => {
          const picture = decoded[i];
          if (picture) this.draw(picture, image.x, image.y, image.full ? image : null);
          // The tiles of one frame count once
          if (image.sequence !== lastSequence) this.frames += 1;
          lastSequence = image.sequence;
        });
      } catch (error) {
        console.error("Frame render error:", error);
        await new Promise((resolve) => setTimeout(resolve, 500));
      }
    }
  }

  pushH264(base64: string) {
    if (this.failed) return;
    if (!webCodecs.VideoDecoder) {
      this.fail("VideoDecoder is not available");
      return;
    }
    const data = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
    const headers = findHeaders(data);
    const sps = headers.find((i) => (data[i] & 0x1f) === 7);
    const isKey = headers.some((i) => (data[i] & 0x1f) === 5);

    try {
      if (isKey && sps !== undefined) {
        // Profile, constraints and level as the encoder declared them
        const profile = [...data.subarray(sps + 1, sps + 4)].map((b) => b.toString(16).padStart(2, "0")).join("");
        this.openDecoder(webCodecs.VideoDecoder, `avc1.${profile}`);
      }
      // Nothing can be decoded before the first keyframe
      if (!this.decoder) return;

      const now = performance.now();
      if (this.waiting === 0) this.waitingSince = now;
      this.waiting += 1;
      if (this.waiting > 10 && now - this.waitingSince > 2500) {
        this.fail("the decoder returns no pictures");
        return;
      }
      this.decoder.decode(
        new webCodecs.EncodedVideoChunk({ type: isKey ? "key" : "delta", timestamp: now * 1000, data })
      );
    } catch (error) {
      this.handleError(error);
    }
  }

  private async decodeImage(image: ScreenImage): Promise<HTMLImageElement | null> {
    const element = new Image();
    element.src = `data:image/jpeg;base64,${image.jpeg_base64}`;
    try {
      await element.decode();
      return element;
    } catch {
      return null;
    }
  }

  private draw(picture: CanvasImageSource, x: number, y: number, size: { width: number; height: number } | null) {
    if (size && (this.canvas.width !== size.width || this.canvas.height !== size.height)) {
      this.canvas.width = size.width;
      this.canvas.height = size.height;
    }
    this.canvas.getContext("2d", { alpha: false })?.drawImage(picture, x, y);
  }

  private openDecoder(Decoder: typeof VideoDecoder, codec: string) {
    if (this.decoder && this.codec === codec) return;
    this.closeDecoder();
    const decoder = new Decoder({
      output: (frame) => {
        this.waiting = 0;
        this.decodedAny = true;
        if (decoder === this.decoder) {
          this.draw(frame, 0, 0, { width: frame.displayWidth, height: frame.displayHeight });
          this.frames += 1;
        }
        frame.close();
      },
      error: (error) => {
        if (decoder === this.decoder) this.handleError(error);
      },
    });
    this.decoder = decoder;
    this.codec = codec;
    decoder.configure({ codec, optimizeForLatency: true });
  }

  private closeDecoder() {
    const decoder = this.decoder;
    this.decoder = null;
    this.waiting = 0;
    if (decoder && decoder.state !== "closed") decoder.close();
  }

  /** Give a decoder that worked before one more chance; otherwise stop using H.264 */
  private handleError(error: unknown) {
    console.error("H.264 decoder error:", error);
    const now = performance.now();
    if (!this.decodedAny || now - this.lastErrorAt < 10_000) {
      this.fail(String(error));
      return;
    }
    this.lastErrorAt = now;
    this.closeDecoder();
    // Asking for the codec again makes the host send a keyframe
    invoke("set_video_codec", { codec: "h264" }).catch(console.error);
  }

  private fail(reason: string) {
    this.closeDecoder();
    this.failed = true;
    this.onH264Failed(reason);
  }
}

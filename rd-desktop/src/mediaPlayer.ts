import { invoke } from "@tauri-apps/api/core";
import { api } from "./backend";

// Record kinds and layout: see src-tauri/src/media.rs
const JPEG = 1;
const H264 = 2;
const AUDIO = 3;
const HEADER_SIZE = 28;

interface MediaRecord {
  kind: number;
  full: boolean;
  values: number[];
  data: Uint8Array<ArrayBuffer>;
}

function parseBatch(buffer: ArrayBuffer): MediaRecord[] {
  const view = new DataView(buffer);
  const records: MediaRecord[] = [];
  let offset = 0;
  while (offset + HEADER_SIZE <= buffer.byteLength) {
    const number = (index: number) => view.getUint32(offset + 4 * index, true);
    const length = number(6);
    records.push({
      kind: view.getUint8(offset),
      full: view.getUint8(offset + 1) === 1,
      values: [1, 2, 3, 4, 5].map(number),
      data: new Uint8Array(buffer, offset + HEADER_SIZE, length),
    });
    offset += HEADER_SIZE + Math.ceil(length / 4) * 4;
  }
  return records;
}

// WebCodecs is missing in some webviews, so it is looked up at runtime
const webCodecs = window as unknown as {
  VideoDecoder?: typeof VideoDecoder;
  EncodedVideoChunk: typeof EncodedVideoChunk;
};

/** Plays the sound of the remote device with little delay */
class AudioPlayer {
  /** Longest sound waiting to be played; more is dropped to stay close to the picture */
  private static readonly MAX_DELAY = 0.25;
  private static readonly START_DELAY = 0.06;

  private context: AudioContext | null = null;
  private nextStart = 0;

  play(sampleRate: number, channels: number, data: Uint8Array<ArrayBuffer>) {
    const frames = Math.floor(data.byteLength / 2 / channels);
    if (!frames) return;
    this.context ??= new AudioContext({ latencyHint: "interactive" });
    const { context } = this;
    if (context.state === "suspended") context.resume();

    const ahead = this.nextStart - context.currentTime;
    if (ahead > AudioPlayer.MAX_DELAY) return;
    if (ahead < 0) this.nextStart = context.currentTime + AudioPlayer.START_DELAY;

    const samples = new DataView(data.buffer, data.byteOffset, data.byteLength);
    const buffer = context.createBuffer(channels, frames, sampleRate);
    for (let channel = 0; channel < channels; channel++) {
      const output = buffer.getChannelData(channel);
      for (let i = 0; i < frames; i++) output[i] = samples.getInt16((i * channels + channel) * 2, true) / 32768;
    }
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.connect(context.destination);
    source.start(this.nextStart);
    this.nextStart += buffer.duration;
  }

  close() {
    this.context?.close();
    this.context = null;
    this.nextStart = 0;
  }
}

/** Shows the remote screen, as JPEG frames and tiles or as an H.264 stream, and plays the sound. */
export class MediaPlayer {
  /** Pictures drawn and bytes received since the owner last reset them */
  frames = 0;
  bytes = 0;

  private audio = new AudioPlayer();
  private lastJpeg = -1;
  private decoder: VideoDecoder | null = null;
  private codec = "";
  private failed = false;
  private decodedAny = false;
  private lastErrorAt = -Infinity;
  /** Chunks fed since the last decoded picture, and when the first of them was */
  private waiting = 0;
  private waitingSince = 0;
  /** Chunks whose pictures have not come out of the decoder yet */
  private decoding = 0;
  private onDecoded: (() => void) | null = null;

  /** `onH264Failed` is called once when this computer cannot decode the stream. */
  constructor(
    private canvas: HTMLCanvasElement,
    private onDraw: () => void,
    private onH264Failed: (reason: string) => void,
  ) {}

  /** Fetch and play everything until `signal` is aborted */
  async run(signal: AbortSignal) {
    while (!signal.aborted) {
      try {
        const batch = await invoke<ArrayBuffer>("next_media");
        if (signal.aborted) break;
        this.bytes += batch.byteLength;
        await this.play(parseBatch(batch), signal);
      } catch (error) {
        console.error("Media error:", error);
        await new Promise((resolve) => setTimeout(resolve, 500));
      }
    }
    this.closeDecoder();
    this.audio.close();
  }

  /** Try H.264 again after it failed */
  retryH264() {
    this.closeDecoder();
    this.failed = false;
    this.decodedAny = false;
    this.lastErrorAt = -Infinity;
  }

  stopAudio() {
    this.audio.close();
  }

  private async play(records: MediaRecord[], signal: AbortSignal) {
    // Decode in parallel, draw in order
    const pictures = records.map((record) =>
      record.kind === JPEG ? createImageBitmap(new Blob([record.data], { type: "image/jpeg" })).catch(() => null) : null
    );
    for (const [i, { kind, full, values, data }] of records.entries()) {
      if (kind === JPEG) {
        const picture = await pictures[i];
        if (!picture) continue;
        const [sequence, x, y, width, height] = values;
        // A video picture from before must not cover this tile
        if (!full) await this.decoded();
        if (!signal.aborted) {
          // A late H.264 picture must not cover this one
          if (full) this.closeDecoder();
          this.draw(picture, x, y, full ? { width, height } : null);
          // The tiles of one frame count once
          if (sequence !== this.lastJpeg) this.frames += 1;
          this.lastJpeg = sequence;
        }
        picture.close();
      } else if (kind === H264) {
        this.decode(data, full);
      } else if (kind === AUDIO) {
        this.audio.play(values[0], values[1], data);
      }
    }
  }

  /** Resolves once the decoder has returned everything. Some keep the last picture back, so not for long. */
  private async decoded() {
    if (!this.decoder || this.decoding <= 0) return;
    await new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, 100);
      this.onDecoded = () => {
        clearTimeout(timer);
        resolve();
      };
    });
    this.onDecoded = null;
    this.decoding = 0;
  }

  private draw(picture: CanvasImageSource, x: number, y: number, size: { width: number; height: number } | null) {
    if (size && (this.canvas.width !== size.width || this.canvas.height !== size.height)) {
      this.canvas.width = size.width;
      this.canvas.height = size.height;
    }
    this.canvas.getContext("2d", { alpha: false })?.drawImage(picture, x, y);
    this.onDraw();
  }

  private decode(data: Uint8Array<ArrayBuffer>, isKey: boolean) {
    if (this.failed) return;
    if (!webCodecs.VideoDecoder) {
      this.fail("VideoDecoder is not available");
      return;
    }
    try {
      if (isKey) {
        // Profile, constraints and level as the encoder declared them, right after the SPS header
        const profile = [...data.subarray(5, 8)].map((b) => b.toString(16).padStart(2, "0")).join("");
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
      this.decoding += 1;
    } catch (error) {
      this.handleError(error);
    }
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
          this.decoding -= 1;
          if (this.decoding <= 0) this.onDecoded?.();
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
    this.decoding = 0;
    this.onDecoded?.();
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
    api.setCodec("h264").catch(console.error);
  }

  private fail(reason: string) {
    this.closeDecoder();
    this.failed = true;
    this.onH264Failed(reason);
  }
}

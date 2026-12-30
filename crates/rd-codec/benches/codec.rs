//! Time per 1080p frame for each step of the video pipeline. Run with `cargo bench -p rd-codec`.

use criterion::{criterion_group, criterion_main, Criterion};
use rd_codec::{encode_jpeg, find_changes, H264Encoder};
use rd_core::{PixelFormat, ScreenFrame};

/// Synthetic page of text, scrolled down by `scroll` pixels
fn page(width: u32, height: u32, scroll: u32) -> ScreenFrame {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in scroll..scroll + height {
        for x in 0..width {
            let glyph = (x / 7).wrapping_mul(2_654_435_761) ^ (y / 2).wrapping_mul(40_503) ^ (y / 18 * 97);
            let ink = y % 18 < 11 && x % 7 < 5 && (glyph >> 7) & 3 == 0;
            let value = if ink { 40 } else { 245 };
            data.extend_from_slice(&[value, value, if x < width / 5 { value / 2 } else { value }, 255]);
        }
    }
    ScreenFrame { data, width, height, format: PixelFormat::Bgra }
}

fn benches(c: &mut Criterion) {
    let frames: Vec<_> = (0..6).map(|i| page(1920, 1080, i * 24)).collect();
    let mut group = c.benchmark_group("1080p");
    group.sample_size(30);

    let same = frames[0].clone();
    group.bench_function("compare, unchanged", |b| b.iter(|| find_changes(&frames[0], &same)));

    let mut encoder = H264Encoder::new(6_000_000, 30.0).unwrap();
    group.bench_function("h264, unchanged", |b| b.iter(|| encoder.encode(&frames[0]).unwrap()));

    let mut encoder = H264Encoder::new(6_000_000, 30.0).unwrap();
    let mut next = frames.iter().cycle();
    group.bench_function("h264, scrolling", |b| b.iter(|| encoder.encode(next.next().unwrap()).unwrap()));

    group.bench_function("jpeg, whole frame", |b| b.iter(|| encode_jpeg(&frames[0], 70).unwrap()));
    group.finish();
}

criterion_group!(all, benches);
criterion_main!(all);

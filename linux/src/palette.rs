//! Four mesh colours from a cover, the way the phone build samples them:
//! luminous, saturated blobs rather than the muddy average of the image.

use gtk::gdk;
use gtk::prelude::*;

/// The fallback mesh, from the original MeshGradient.
pub const FALLBACK: [[f32; 3]; 4] = [
    [0x3A as f32 / 255.0, 0x1C as f32 / 255.0, 0x71 as f32 / 255.0],
    [0xD7 as f32 / 255.0, 0x6D as f32 / 255.0, 0x77 as f32 / 255.0],
    [0x2B as f32 / 255.0, 0x58 as f32 / 255.0, 0x76 as f32 / 255.0],
    [0xFF as f32 / 255.0, 0xAF as f32 / 255.0, 0x7B as f32 / 255.0],
];

pub fn extract(texture: &gdk::Texture) -> [[f32; 3]; 4] {
    let mut dl = gdk::TextureDownloader::new(texture);
    dl.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = dl.download_bytes();
    let (w, h) = (texture.width() as usize, texture.height() as usize);
    if w == 0 || h == 0 {
        return FALLBACK;
    }
    // ~48×48 samples are plenty for four colours.
    let step = (w.max(h) / 48).max(1);
    let mut samples: Vec<[f32; 3]> = Vec::with_capacity(2400);
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = y * stride + x * 4;
            if i + 3 >= bytes.len() {
                continue;
            }
            samples.push([bytes[i] as f32 / 255.0, bytes[i + 1] as f32 / 255.0, bytes[i + 2] as f32 / 255.0]);
        }
    }
    if samples.len() < 8 {
        return FALLBACK;
    }
    let mut centres = kmeans(&samples, 6);
    // Prefer vivid, mid-bright clusters; the mesh glows rather than greys out.
    centres.sort_by(|a, b| vividness(&b.0).partial_cmp(&vividness(&a.0)).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = FALLBACK;
    for (i, slot) in out.iter_mut().enumerate() {
        let c = centres.get(i).map(|c| c.0).unwrap_or(centres[0].0);
        *slot = tune(c);
    }
    out
}

fn vividness(c: &[f32; 3]) -> f32 {
    let (s, l) = sat_light(c);
    s * 0.8 + (1.0 - (l - 0.5).abs() * 2.0) * 0.4
}

fn sat_light(c: &[f32; 3]) -> (f32, f32) {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let l = (max + min) / 2.0;
    let s = if max == min { 0.0 } else { (max - min) / (1.0 - (2.0 * l - 1.0).abs()).max(1e-4) };
    (s.min(1.0), l)
}

/// Lifts saturation a little and keeps lightness in a range text reads over.
fn tune(c: [f32; 3]) -> [f32; 3] {
    let (h, s, l) = to_hsl(c);
    from_hsl(h, (s * 1.15).min(0.95), l.clamp(0.22, 0.62))
}

fn to_hsl(c: [f32; 3]) -> (f32, f32, f32) {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if max == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    } / 6.0;
    (h, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h * 6.0;
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r + m, g + m, b + m]
}

fn kmeans(samples: &[[f32; 3]], k: usize) -> Vec<([f32; 3], usize)> {
    let mut centres: Vec<[f32; 3]> = (0..k).map(|i| samples[i * samples.len() / k]).collect();
    let mut counts = vec![0usize; k];
    for _ in 0..8 {
        let mut sums = vec![[0f32; 3]; k];
        counts.iter_mut().for_each(|c| *c = 0);
        for s in samples {
            let mut best = 0;
            let mut best_d = f32::MAX;
            for (i, c) in centres.iter().enumerate() {
                let d = (s[0] - c[0]).powi(2) + (s[1] - c[1]).powi(2) + (s[2] - c[2]).powi(2);
                if d < best_d {
                    best_d = d;
                    best = i;
                }
            }
            counts[best] += 1;
            for j in 0..3 {
                sums[best][j] += s[j];
            }
        }
        for i in 0..k {
            if counts[i] > 0 {
                for j in 0..3 {
                    centres[i][j] = sums[i][j] / counts[i] as f32;
                }
            }
        }
    }
    let total = samples.len();
    centres
        .into_iter()
        .zip(counts)
        // Clusters under 3% of the cover are specks, not colours.
        .filter(|(_, n)| *n * 33 >= total)
        .collect::<Vec<_>>()
        .into_iter()
        .chain(std::iter::once((FALLBACK[0], 0)))
        .collect()
}

pub fn rgba(c: [f32; 3], alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(c[0], c[1], c[2], alpha)
}

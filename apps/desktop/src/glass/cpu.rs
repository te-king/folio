//! Glass for snapshots, drawn without a GPU.
use super::{Glass, Pass, split, weights};
use anyrender::{ImageRenderer, Scene};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use peniko::{Blob, ImageAlphaType, ImageData, ImageFormat};
use std::sync::Arc;

/// Draw a page to premultiplied RGBA.
pub fn render(scene: Scene, width: u32, height: u32, scale: f64) -> Vec<u8> {
    let mut page = vec![0; width as usize * height as usize * 4];
    for mut pass in split(scene, width, height, scale) {
        for glass in std::mem::take(&mut pass.glass) {
            let image = blur(&page, width, height, glass);
            pass.show(glass, image);
        }
        compose(&mut page, width, &pass);
    }
    page
}

fn compose(page: &mut [u8], width: u32, pass: &Pass) {
    let (w, h, transform) = pass.window();
    let mut layer = vec![0; w as usize * h as usize * 4];
    VelloCpuImageRenderer::new(w, h).render(|p| pass.scene.replay(p, transform), &mut layer);
    let rows = page
        .chunks_exact_mut(width as usize * 4)
        .skip(pass.area.y0 as usize);
    for (row, layer) in rows.zip(layer.chunks_exact(w as usize * 4)) {
        let row = &mut row[pass.area.x0 as usize * 4..];
        for (under, over) in row.chunks_exact_mut(4).zip(layer.chunks_exact(4)) {
            let rest = 255 - u32::from(over[3]);
            for (under, over) in under.iter_mut().zip(over) {
                *under = over.saturating_add(((u32::from(*under) * rest + 127) / 255) as u8);
            }
        }
    }
}

type Pixel = [f32; 3];

fn blur(page: &[u8], width: u32, height: u32, glass: Glass) -> ImageData {
    let small = reduce(page, width, height, glass);
    let weights = weights(glass.deviation);
    let (w, h) = (glass.size.0 as usize, glass.size.1 as usize);
    // Each run swaps rows and columns, so the second puts them back.
    let blurred = blur_rows(&blur_rows(&small, w, h, &weights), h, w, &weights);
    let bytes: Vec<u8> = blurred
        .iter()
        .flat_map(|&[r, g, b]| [r, g, b, 255.])
        .map(|v| v.round() as u8)
        .collect();
    ImageData {
        data: Blob::new(Arc::new(bytes)),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width: glass.size.0,
        height: glass.size.1,
    }
}

/// Average squares of pixels. Pixels outside the page repeat its edge.
fn reduce(page: &[u8], width: u32, height: u32, glass: Glass) -> Vec<Pixel> {
    let side = glass.reduction as i32;
    let at = |v: i32, size: u32| v.clamp(0, size as i32 - 1) as usize;
    let mut small = Vec::with_capacity(glass.size.0 as usize * glass.size.1 as usize);
    for y in 0..glass.size.1 as i32 {
        for x in 0..glass.size.0 as i32 {
            let mut sum = [0; 3];
            for dy in 0..side {
                let row = at((glass.origin.1 + y) * side + dy, height) * width as usize;
                for dx in 0..side {
                    let from = (row + at((glass.origin.0 + x) * side + dx, width)) * 4;
                    for (sum, value) in sum.iter_mut().zip(&page[from..]) {
                        *sum += u32::from(*value);
                    }
                }
            }
            small.push(sum.map(|v| v as f32 / (side * side) as f32));
        }
    }
    small
}

fn blur_rows(from: &[Pixel], w: usize, h: usize, weights: &[f32]) -> Vec<Pixel> {
    let mut to = vec![[0.; 3]; from.len()];
    for (y, row) in from.chunks_exact(w).enumerate() {
        for x in 0..w {
            let sum = &mut to[x * h + y];
            for (i, weight) in weights.iter().enumerate() {
                let before = row[x.saturating_sub(i)];
                let after = row[(x + i).min(w - 1)];
                for c in 0..3 {
                    let both = if i == 0 {
                        before[c]
                    } else {
                        before[c] + after[c]
                    };
                    sum[c] += both * weight;
                }
            }
        }
    }
    to
}

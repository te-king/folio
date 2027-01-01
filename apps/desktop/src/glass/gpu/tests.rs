use super::super::{
    cpu,
    tests::{HEIGHT, WIDTH, record},
};
use super::*;

const PAGE_HTML: &str = "<div class=glass style='left:20px;box-shadow:0 0 20px #0008'>One</div>
    <div class=glass style='left:120px;top:100px;background:#f008'>Two
    <div class=glass style='width:60px;left:120px;top:20px'>Three</div></div>";

fn gpu() -> DeviceHandle {
    let context = WGPUContext::new();
    pollster::block_on(context.create_device_handle(None)).expect("no GPU")
}

/// Paint a page several times to one texture, and read the last one.
fn paint(gpu: &DeviceHandle, pages: &[&str]) -> Vec<u8> {
    let mut painter = Painter::new(gpu);
    let page = painter.texture((WIDTH, HEIGHT), PAGE | wgpu::TextureUsages::COPY_SRC);
    for body in pages {
        painter.paint(record(body), &page, 1.);
    }
    let row = (WIDTH * 4).next_multiple_of(256);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        page.texture().as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        page.texture().size(),
    );
    gpu.queue.submit([encoder.finish()]);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.unwrap());
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let data = buffer.slice(..).get_mapped_range().unwrap();
    data.chunks_exact(row as usize)
        .flat_map(|r| r[..WIDTH as usize * 4].to_vec())
        .collect()
}

#[test]
#[ignore = "requires a GPU or software Vulkan"]
fn gpu_glass_matches_the_snapshot_renderer() {
    let gpu = gpu();
    // Textures left from other pages must not show.
    let other = "<div class=glass style='left:200px;width:190px'></div>";
    let drawn = paint(&gpu, &[other, PAGE_HTML, other, PAGE_HTML]);
    let expected = cpu::render(record(PAGE_HTML), WIDTH, HEIGHT, 1.);
    let differs = |tolerance: u8| {
        drawn
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > tolerance))
            .count()
    };
    let total = (WIDTH * HEIGHT) as usize;
    // Edges of text and corners are smoothed differently.
    assert!(differs(6) < total / 50, "{} of {total}", differs(6));
}

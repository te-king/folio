use super::{Canvas, Color};
use anyhow::{Context, Result};
use std::{fs::File, io::BufWriter, path::Path};
use vello::{
    AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene,
    kurbo::Affine,
    util::{DeviceHandle, RenderContext},
    wgpu::*,
};

pub(crate) fn renderer(d: &DeviceHandle) -> Result<Renderer> {
    let info = d.adapter().get_info();
    eprintln!("Vello · {} ({:?})", info.name, info.backend);
    Ok(Renderer::new(
        &d.device,
        RendererOptions {
            antialiasing_support: AaSupport::area_only(),
            ..Default::default()
        },
    )?)
}
pub(crate) fn paint(
    renderer: &mut Renderer,
    d: &DeviceHandle,
    canvas: &Canvas,
    target: &TextureView,
    w: u32,
    h: u32,
    scale: f64,
) -> Result<()> {
    let mut scene = Scene::new();
    let source = if scale == 1. {
        &canvas.scene
    } else {
        scene.append(&canvas.scene, Some(Affine::scale(scale)));
        &scene
    };
    renderer.render_to_texture(
        &d.device,
        &d.queue,
        source,
        target,
        &RenderParams {
            width: w,
            height: h,
            base_color: Color::from_rgb8(235, 234, 248),
            antialiasing_method: AaConfig::Area,
        },
    )?;
    Ok(())
}
/// Offscreen Vello render with GPU readback. Row pitch need not equal PNG stride.
pub fn snapshot(canvas: &Canvas, w: u32, h: u32, path: &Path) -> Result<()> {
    let mut ctx = RenderContext::new();
    let index = pollster::block_on(ctx.device(None))
        .context("No compute adapter. Check the Vulkan driver (Mesa lavapipe also works).")?;
    let d = &ctx.devices[index];
    let mut renderer = renderer(d)?;
    let size = Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let texture = d.device.create_texture(&TextureDescriptor {
        label: Some("Folio export"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::STORAGE_BINDING | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    paint(
        &mut renderer,
        d,
        canvas,
        &texture.create_view(&Default::default()),
        w,
        h,
        1.,
    )?;
    let pitch = (w * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
    let buf = d.device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(pitch) * u64::from(h),
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = d.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buf,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(h),
            },
        },
        size,
    );
    d.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    d.device.poll(PollType::wait_indefinitely())?;
    rx.recv()??;
    let data = buf.slice(..).get_mapped_range();
    let pixels: Vec<u8> = data
        .chunks_exact(pitch as usize)
        .flat_map(|row| &row[..(w * 4) as usize])
        .copied()
        .collect();
    let mut png = png::Encoder::new(BufWriter::new(File::create(path)?), w, h);
    png.set_color(png::ColorType::Rgba);
    png.write_header()?.write_image_data(&pixels)?;
    Ok(())
}

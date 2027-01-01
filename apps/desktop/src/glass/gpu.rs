//! The window's renderer: Vello, with glass between its passes.
use super::{Glass, Pass, split, weights};
use anyrender::{RenderContext, Scene, WindowHandle, WindowRenderer};
use anyrender_vello::VelloScenePainter;
use peniko::{Color, ImageData};
use std::sync::Arc;
use vello::{
    AaConfig, AaSupport, RenderParams, RendererOptions,
    wgpu::{self, util::DeviceExt},
};
use wgpu_context::{
    DeviceHandle, SurfaceRenderer, SurfaceRendererConfiguration, TextureConfiguration, WGPUContext,
};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Vello writes the page, the blur reads it and later passes are drawn over it.
const PAGE: wgpu::TextureUsages = wgpu::TextureUsages::STORAGE_BINDING
    .union(wgpu::TextureUsages::TEXTURE_BINDING)
    .union(wgpu::TextureUsages::RENDER_ATTACHMENT);

pub struct Renderer {
    context: WGPUContext,
    active: Option<(SurfaceRenderer<'static>, Painter)>,
    scene: Scene,
    scale: f64,
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            context: WGPUContext::new(),
            active: None,
            scene: Scene::new(),
            scale: 1.,
        }
    }

    /// Pixels for each CSS pixel, which a recorded page does not say.
    pub fn set_scale(&mut self, scale: f64) {
        self.scale = scale;
    }
}

impl RenderContext for Renderer {}
impl WindowRenderer for Renderer {
    type ScenePainter<'a> = Scene;

    fn resume<F: FnOnce() + 'static>(
        &mut self,
        window: Arc<dyn WindowHandle>,
        width: u32,
        height: u32,
        on_ready: F,
    ) {
        let config = SurfaceRendererConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            formats: vec![FORMAT, wgpu::TextureFormat::Bgra8Unorm],
            width,
            height,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 1,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
        };
        let page = TextureConfiguration {
            usage: PAGE,
            format: FORMAT,
            alpha_conversion: None,
        };
        let surface = self
            .context
            .create_surface_renderer(window, config, Some(page));
        let surface = pollster::block_on(surface).expect("no GPU can show the window");
        let painter = Painter::new(&surface.device_handle);
        self.active = Some((surface, painter));
        on_ready();
    }

    fn complete_resume(&mut self) -> bool {
        self.is_active()
    }

    fn suspend(&mut self) {
        self.active = None;
    }

    fn is_active(&self) -> bool {
        self.active.is_some()
    }

    fn set_size(&mut self, width: u32, height: u32) {
        if let Some((surface, _)) = &mut self.active {
            surface.resize(width, height);
        }
    }

    fn render<F: FnOnce(&mut Scene)>(&mut self, draw: F) {
        let Some((surface, painter)) = &mut self.active else {
            return;
        };
        self.scene.commands.clear();
        draw(&mut self.scene);
        let Ok(page) = surface.target_texture_view() else {
            surface.clear_surface_texture();
            return;
        };
        painter.paint(std::mem::take(&mut self.scene), &page, self.scale);
        drop(page);
        if surface.maybe_blit_and_present().is_ok() {
            // Show input soon rather than queue frames.
            let _ = surface.device().poll(wgpu::PollType::wait_indefinitely());
        }
    }
}

/// Draws pages to a texture.
struct Painter {
    gpu: DeviceHandle,
    vello: vello::Renderer,
    scene: vello::Scene,
    reduce: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
    /// The pass being drawn. At least as large as it needs to be.
    layer: Option<wgpu::TextureView>,
    /// Blurred copies for reuse, in the order of the last page's glass.
    copies: Vec<Copy>,
}

struct Copy {
    size: (u32, u32),
    /// The result, which Vello reads through `image`.
    result: wgpu::TextureView,
    /// Holds the picture after the first of two steps.
    half: wgpu::TextureView,
    image: ImageData,
}

impl Painter {
    fn new(gpu: &DeviceHandle) -> Self {
        let options = RendererOptions {
            antialiasing_support: AaSupport::all(),
            use_cpu: false,
            num_init_threads: None,
            pipeline_cache: None,
        };
        let vello = vello::Renderer::new(&gpu.device, options).expect("the GPU cannot run Vello");
        let shader = gpu
            .device
            .create_shader_module(wgpu::include_wgsl!("blur.wgsl"));
        let pipeline = |name, blend| {
            gpu.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(name),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("cover"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(name),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: FORMAT,
                            blend,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
        };
        Self {
            vello,
            scene: vello::Scene::new(),
            reduce: pipeline("reduce", None),
            blur: pipeline("blur", None),
            // Vello does not premultiply its output.
            compose: pipeline("compose", Some(wgpu::BlendState::ALPHA_BLENDING)),
            layer: None,
            copies: Vec::new(),
            gpu: gpu.clone(),
        }
    }

    fn paint(&mut self, scene: Scene, page: &wgpu::TextureView, scale: f64) {
        let (width, height) = (page.texture().width(), page.texture().height());
        let mut used = 0;
        for (i, mut pass) in split(scene, width, height, scale).into_iter().enumerate() {
            let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
            for glass in std::mem::take(&mut pass.glass) {
                let image = self.blur(&mut encoder, page, used, glass);
                pass.show(glass, image);
                used += 1;
            }
            self.gpu.queue.submit([encoder.finish()]);
            if i == 0 {
                self.draw(&pass, page, Color::WHITE);
            } else {
                let layer = self.layer((width, height));
                self.draw(&pass, &layer, Color::TRANSPARENT);
                self.compose(&pass, &layer, page);
            }
        }
        for copy in self.copies.drain(used..) {
            self.vello.unregister_texture(copy.image);
        }
    }

    fn draw(&mut self, pass: &Pass, target: &wgpu::TextureView, base_color: Color) {
        let (width, height, transform) = pass.window();
        self.scene.reset();
        pass.scene
            .replay(&mut VelloScenePainter::new(&mut self.scene), transform);
        let params = RenderParams {
            base_color,
            width,
            height,
            antialiasing_method: AaConfig::Msaa16,
        };
        self.vello
            .render_to_texture(
                &self.gpu.device,
                &self.gpu.queue,
                &self.scene,
                target,
                &params,
            )
            .expect("failed to render");
    }

    fn texture(&self, size: (u32, u32), usage: wgpu::TextureUsages) -> wgpu::TextureView {
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glass"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage,
            view_formats: &[],
        });
        texture.create_view(&Default::default())
    }

    fn layer(&mut self, size: (u32, u32)) -> wgpu::TextureView {
        let old = self.layer.take().filter(|l| {
            let texture = l.texture();
            (texture.width(), texture.height()) == size
        });
        let layer = old.unwrap_or_else(|| {
            let usage = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING;
            self.texture(size, usage)
        });
        self.layer = Some(layer.clone());
        layer
    }

    /// Make room for a blurred copy, and keep the last frame's if it fits.
    fn copy(&mut self, index: usize, size: (u32, u32)) -> &Copy {
        if self.copies.get(index).is_none_or(|c| c.size != size) {
            let usage =
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
            let result = self.texture(size, usage | wgpu::TextureUsages::COPY_SRC);
            let copy = Copy {
                size,
                half: self.texture(size, usage),
                image: self.vello.register_texture(result.texture().clone()),
                result,
            };
            if let Some(old) = self.copies.get_mut(index) {
                let old = std::mem::replace(old, copy);
                self.vello.unregister_texture(old.image);
            } else {
                self.copies.push(copy);
            }
        }
        // Vello keeps what it read last time unless told otherwise.
        self.vello
            .mark_override_image_dirty(&self.copies[index].image);
        &self.copies[index]
    }

    fn blur(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        page: &wgpu::TextureView,
        index: usize,
        glass: Glass,
    ) -> ImageData {
        let copy = self.copy(index, glass.size);
        let (result, half, image) = (copy.result.clone(), copy.half.clone(), copy.image.clone());
        let options = Options {
            origin: glass.origin,
            reduction: glass.reduction,
            reach: weights(glass.deviation).len() as u32 - 1,
            step: (0, 0),
            deviation: glass.deviation,
        };
        let across = Options {
            step: (1, 0),
            ..options
        };
        let down = Options {
            step: (0, 1),
            ..options
        };
        self.step(encoder, &self.reduce, page, &result, options, None);
        self.step(encoder, &self.blur, &result, &half, across, None);
        self.step(encoder, &self.blur, &half, &result, down, None);
        image
    }

    fn compose(&self, pass: &Pass, layer: &wgpu::TextureView, page: &wgpu::TextureView) {
        let (width, height, _) = pass.window();
        let (x, y) = (pass.area.x0 as u32, pass.area.y0 as u32);
        let options = Options {
            origin: (x as i32, y as i32),
            ..Options::default()
        };
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let area = Some([x, y, width, height]);
        self.step(&mut encoder, &self.compose, layer, page, options, area);
        self.gpu.queue.submit([encoder.finish()]);
    }

    /// Run a shader over the target, or over part of it and keep the rest.
    fn step(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        options: Options,
        area: Option<[u32; 4]>,
    ) {
        let bytes = options.bytes();
        let uniform = self
            .gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("glass"),
                contents: &bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bindings = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("glass"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            });
        let load = match area {
            Some(_) => wgpu::LoadOp::Load,
            None => wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("glass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some([x, y, w, h]) = area {
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// `Options` in `blur.wgsl`.
#[derive(Clone, Copy, Default)]
struct Options {
    origin: (i32, i32),
    reduction: u32,
    reach: u32,
    step: (i32, i32),
    deviation: f32,
}

impl Options {
    fn bytes(self) -> [u8; 32] {
        let words = [
            self.origin.0.to_ne_bytes(),
            self.origin.1.to_ne_bytes(),
            self.reduction.to_ne_bytes(),
            self.reach.to_ne_bytes(),
            self.step.0.to_ne_bytes(),
            self.step.1.to_ne_bytes(),
            self.deviation.to_ne_bytes(),
            [0; 4],
        ];
        let mut bytes = [0; 32];
        bytes.as_chunks_mut().0.copy_from_slice(&words);
        bytes
    }
}

#[cfg(test)]
pub(super) mod tests;

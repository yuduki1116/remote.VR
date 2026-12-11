use crate::state::*;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;
use std::time::Instant;

pub const PANEL_W: u32 = 1920;
pub const PANEL_H: u32 = 1080;
pub const PANEL_PPP: f32 = 1.5;
const FMT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    mvp: [[f32; 4]; 4],
    inv_vp: [[f32; 4]; 4],
    color: [f32; 4],
}

pub struct SceneParams {
    pub q_head: Quat, // recentered head orientation
    pub ipd_m: f32,
    pub fov_h_deg: f32,
    pub panel_dist: f32,
    pub panel_width: f32,
    pub panel_y: f32,
    pub passthrough: bool,
    pub passthrough_dist: f32,
    pub cam: Option<Arc<CamFrame>>,
    pub cam_quat: Quat, // recentered orientation at capture time
}

pub fn fov_v_deg(fov_h_deg: f32) -> f32 {
    let tan_h = (fov_h_deg.to_radians() * 0.5).tan();
    let tan_v = tan_h * EYE_H as f32 / EYE_W as f32;
    2.0 * tan_v.atan().to_degrees()
}

struct CamTex {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
    seq: u32,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    sbs: wgpu::Texture,
    sbs_view: wgpu::TextureView,
    readback: wgpu::Buffer,
    panel: wgpu::Texture,
    panel_view: wgpu::TextureView,
    white_view: wgpu::TextureView,
    _white: wgpu::Texture,
    cam: Option<CamTex>,
    egui_rend: egui_wgpu::Renderer,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    p_sky: wgpu::RenderPipeline,
    p_cam: wgpu::RenderPipeline,
    p_panel: wgpu::RenderPipeline,
    ubufs: Vec<wgpu::Buffer>,
    pub adapter_name: String,
}

impl Renderer {
    pub fn new() -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        }))
        .map_err(|e| anyhow::anyhow!("GPUが見つかりません: {e}"))?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("vros"),
            ..Default::default()
        }))?;

        let mk_tex = |label: &str, w: u32, h: u32, fmt: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: fmt,
                usage,
                view_formats: &[],
            })
        };
        let sbs = mk_tex(
            "sbs",
            FRAME_W,
            FRAME_H,
            FMT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let panel = mk_tex(
            "panel",
            PANEL_W,
            PANEL_H,
            FMT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let white = mk_tex(
            "white",
            1,
            1,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &white,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255, 255, 255, 255],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        let sbs_view = sbs.create_view(&Default::default());
        let panel_view = panel.create_view(&Default::default());
        let white_view = white.create_view(&Default::default());

        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (FRAME_W * 4 * FRAME_H) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene-pl"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let mk_pipe = |vs: &str, fs: &str, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vs),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FMT,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let p_sky = mk_pipe("vs_sky", "fs_sky", None);
        let p_cam = mk_pipe("vs_quad", "fs_quad", Some(wgpu::BlendState::ALPHA_BLENDING));
        let p_panel = mk_pipe("vs_quad", "fs_quad", Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));

        let ubufs = (0..6)
            .map(|i| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&format!("u{i}")),
                    size: std::mem::size_of::<Uniforms>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .collect();

        let egui_rend = egui_wgpu::Renderer::new(
            &device,
            FMT,
            egui_wgpu::RendererOptions { dithering: false, ..Default::default() },
        );

        Ok(Renderer {
            device,
            queue,
            sbs,
            sbs_view,
            readback,
            panel,
            panel_view,
            white_view,
            _white: white,
            cam: None,
            egui_rend,
            layout,
            sampler,
            p_sky,
            p_cam,
            p_panel,
            ubufs,
            adapter_name: info.name,
        })
    }

    /// Paints the egui output (home screen) into the panel texture.
    pub fn render_panel(&mut self, ctx: &egui::Context, out: egui::FullOutput) {
        for (id, delta) in &out.textures_delta.set {
            self.egui_rend.update_texture(&self.device, &self.queue, *id, delta);
        }
        let jobs = ctx.tessellate(out.shapes, out.pixels_per_point);
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [PANEL_W, PANEL_H], pixels_per_point: PANEL_PPP };
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("panel") });
        let extra = self.egui_rend.update_buffers(&self.device, &self.queue, &mut enc, &jobs, &sd);
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("panel-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.panel_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                })
                .forget_lifetime();
            self.egui_rend.render(&mut pass, &jobs, &sd);
        }
        self.queue.submit(extra.into_iter().chain(std::iter::once(enc.finish())));
        for id in &out.textures_delta.free {
            self.egui_rend.free_texture(id);
        }
    }

    fn upload_cam(&mut self, cam: &CamFrame) {
        let need_new = match &self.cam {
            Some(c) => c.w != cam.width || c.h != cam.height,
            None => true,
        };
        if need_new {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cam"),
                size: wgpu::Extent3d { width: cam.width, height: cam.height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            self.cam = Some(CamTex { tex, view, w: cam.width, h: cam.height, seq: u32::MAX });
        }
        let c = self.cam.as_mut().unwrap();
        if c.seq != cam.seq {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &c.tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &cam.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(cam.width * 4), rows_per_image: Some(cam.height) },
                wgpu::Extent3d { width: cam.width, height: cam.height, depth_or_array_layers: 1 },
            );
            c.seq = cam.seq;
        }
    }

    fn bind(&self, ubuf: &wgpu::Buffer, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    /// Renders both eyes side by side, reads the frame back and passes the BGRA bytes to `f`.
    /// Returns (render_ms, readback_ms).
    pub fn render_frame(&mut self, p: &SceneParams, f: impl FnOnce(&[u8])) -> (f32, f32) {
        let t0 = Instant::now();
        let use_cam = p.passthrough && p.cam.is_some();
        if use_cam {
            let c = p.cam.clone().unwrap();
            self.upload_cam(&c);
        }

        let tan_h = (p.fov_h_deg.to_radians() * 0.5).tan();
        let tan_v = tan_h * EYE_H as f32 / EYE_W as f32;
        let proj = Mat4::perspective_rh(2.0 * tan_v.atan(), EYE_W as f32 / EYE_H as f32, 0.05, 100.0);

        let panel_h = p.panel_width * 9.0 / 16.0;
        let panel_model = Mat4::from_translation(Vec3::new(0.0, p.panel_y, -p.panel_dist))
            * Mat4::from_scale(Vec3::new(p.panel_width, panel_h, 1.0));
        let cam_model = if let Some(c) = &p.cam {
            let d = p.passthrough_dist;
            let wq = 2.0 * d * (c.fov_deg.to_radians() * 0.5).tan();
            let hq = wq * c.height as f32 / c.width as f32;
            Mat4::from_rotation_translation(p.cam_quat, p.cam_quat * Vec3::new(0.0, 0.0, -d))
                * Mat4::from_scale(Vec3::new(wq, hq, 1.0))
        } else {
            Mat4::IDENTITY
        };

        // uniforms: [eye*3 + {sky, cam, panel}]
        let mut vps = [Mat4::IDENTITY; 2];
        for eye in 0..2 {
            let sign = if eye == 0 { -1.0 } else { 1.0 };
            let pos = p.q_head * Vec3::new(sign * p.ipd_m * 0.5, 0.0, 0.0);
            let view = Mat4::from_rotation_translation(p.q_head, pos).inverse();
            let vp = proj * view;
            vps[eye] = vp;
            let inv = vp.inverse();
            let w = |i: usize, mvp: Mat4, color: [f32; 4]| {
                let u = Uniforms { mvp: mvp.to_cols_array_2d(), inv_vp: inv.to_cols_array_2d(), color };
                self.queue.write_buffer(&self.ubufs[eye * 3 + i], 0, bytemuck::bytes_of(&u));
            };
            w(0, Mat4::IDENTITY, [1.0; 4]);
            w(1, vp * cam_model, [1.0, 1.0, 1.0, 1.0]);
            w(2, vp * panel_model, [1.0; 4]);
        }

        let cam_view = self.cam.as_ref().map(|c| &c.view);
        let mut binds: Vec<(wgpu::BindGroup, wgpu::BindGroup, wgpu::BindGroup)> = Vec::new();
        for eye in 0..2 {
            let sky = self.bind(&self.ubufs[eye * 3], &self.white_view);
            let cam = self.bind(&self.ubufs[eye * 3 + 1], cam_view.unwrap_or(&self.white_view));
            let panel = self.bind(&self.ubufs[eye * 3 + 2], &self.panel_view);
            binds.push((sky, cam, panel));
        }

        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("eyes"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.sbs_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            for eye in 0..2 {
                pass.set_viewport((eye as u32 * EYE_W) as f32, 0.0, EYE_W as f32, EYE_H as f32, 0.0, 1.0);
                pass.set_scissor_rect(eye as u32 * EYE_W, 0, EYE_W, EYE_H);
                pass.set_pipeline(&self.p_sky);
                pass.set_bind_group(0, &binds[eye].0, &[]);
                pass.draw(0..3, 0..1);
                if use_cam {
                    pass.set_pipeline(&self.p_cam);
                    pass.set_bind_group(0, &binds[eye].1, &[]);
                    pass.draw(0..6, 0..1);
                }
                pass.set_pipeline(&self.p_panel);
                pass.set_bind_group(0, &binds[eye].2, &[]);
                pass.draw(0..6, 0..1);
            }
        }
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.sbs,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(FRAME_W * 4),
                    rows_per_image: Some(FRAME_H),
                },
            },
            wgpu::Extent3d { width: FRAME_W, height: FRAME_H, depth_or_array_layers: 1 },
        );
        self.queue.submit(std::iter::once(enc.finish()));
        let render_ms = t0.elapsed().as_secs_f32() * 1000.0;

        let t1 = Instant::now();
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        {
            let data = slice.get_mapped_range();
            f(&data);
        }
        self.readback.unmap();
        (render_ms, t1.elapsed().as_secs_f32() * 1000.0)
    }
}

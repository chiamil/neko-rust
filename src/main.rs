use std::sync::Arc;
use std::time::{Duration, Instant};
use wgpu::{Backends, CurrentSurfaceTexture};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop,
                 ControlFlow,
                 EventLoop},
    window::{Window,
             WindowId},
};
use winit::event::{StartCause};
use device_query::{DeviceState, DeviceQuery};
use image::GenericImageView;

const TICK_INTERVAL: Duration = Duration::from_millis(100); // 100ms tick for the cat reacting


pub struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    is_surface_configured: bool,
    device_state: DeviceState,
    diffuse_bind_group: wgpu::BindGroup,
    render_pipeline: wgpu::RenderPipeline,
    sprite_uniform: SpriteUniform,
    sprite_buffer: wgpu::Buffer,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct SpriteUniform {
    pos: [f32; 2],
    size: [f32; 2],
    screen_size: [f32; 2],
    tile: [f32; 2],
}


impl State {
    pub async fn new(window: Arc<Window>) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: Backends::DX12, // selects a renderer for each OS
            flags: Default::default(),
            memory_budget_thresholds: Default::default(),
            backend_options: wgpu::BackendOptions {
                dx12: wgpu::Dx12BackendOptions {
                    presentation_system: wgpu::Dx12SwapchainKind::DxgiFromVisual,
                    ..Default::default()
                },
                ..Default::default()
            },
            display: None,
        });

        let surface = instance.create_surface(window.clone()).unwrap();
        let device_state = DeviceState::new();

        let adapter = instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::None, // none just defaults to whatever gpu
            compatible_surface: Some(&surface), // makes sure were setting the adapter to work on the surface we just created
            ..Default::default() // sets rest to default
        }).await.unwrap();

        log::info!("Using the GPU adapter: {:?}", adapter.get_info().name);
        log::info!("Using the GPU backend: {:?}", adapter.get_info().backend);

        let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor::default()).await.unwrap();
        // request_device returns Device & Queue types

        let size = window.inner_size(); // read window current dimensions
        let capabilities = surface.get_capabilities(&adapter);
        // queries which pixel formats, present modes, and transparency modes the GPU + OS support on this surface

        let alpha_mode = if capabilities // we check if our GPU is capable of transparency in the first place
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PreMultiplied) // we prefer PreMultiplied first
        {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else if capabilities
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PostMultiplied) // fallback
        {
            wgpu::CompositeAlphaMode::PostMultiplied
        } else { // if both fail (neither are supported)
            log::warn!(
                "No transparent alpha mode supported. Falling back to {:?}",
                capabilities.alpha_modes[0] // typically opaque.
            );
            capabilities.alpha_modes[0]
        };

        let surface_format = capabilities.formats.iter()
            .find(|f| f.has_srgb_suffix())
            .copied()
            .unwrap_or(capabilities.formats[0]); // find the surface format by iterating through the surface capabilities
        log::info!("Selected alpha mode is: {:?}", alpha_mode);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.width,
            height: size.height,
            present_mode: capabilities.present_modes[0], // can use PresentMode::Fifo to cap the display rate at the display's framerate,
                                                            // but with this we select the first avail. option
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };

        let is_surface_configured = size.width > 0 && size.height > 0;
        if is_surface_configured {
            surface.configure(&device, &config);
        }

        let diffuse_bytes = include_bytes!("cat.png");
        let diffuse_image = image::load_from_memory(diffuse_bytes).unwrap();
        let diffuse_rgba = diffuse_image.to_rgba8();
        let dimensions = diffuse_image.dimensions();

        let texture_size = wgpu::Extent3d {
            width: dimensions.0,
            height: dimensions.1,
            depth_or_array_layers: 1, // depth 1 = 2D
        };

        let diffuse_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("diffuse_texture"),
            size: texture_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &diffuse_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &diffuse_rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * dimensions.0),
                rows_per_image: Some(dimensions.1),
            },
            texture_size,
        );

        let diffuse_texture_view =
            diffuse_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let diffuse_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let sprite_uniform = SpriteUniform {
            pos: [100.0, 100.0],
            size: [64.0, 64.0],
            screen_size: [size.width as f32, size.height as f32],
            tile: [3.0, 3.0], // idle cat frame
        };

        let sprite_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprite_buffer"),
            size: std::mem::size_of::<SpriteUniform>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&sprite_buffer, 0, bytemuck::bytes_of(&sprite_uniform));

        let texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("texture_bind_group_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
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
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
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

        let diffuse_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("diffuse_bind_group"),
            layout: &texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sprite_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&diffuse_texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&diffuse_sampler),
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let render_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Render Pipeline Layout"),
                bind_group_layouts: &[Some(&texture_bind_group_layout)],
                immediate_size: 0,
            });

        let render_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Render Pipeline"),
            layout: Some(&render_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            window,
            surface,
            device,
            queue,
            config,
            is_surface_configured,
            device_state,
            diffuse_bind_group,
            render_pipeline,
            sprite_uniform,
            sprite_buffer,
        }
    }


    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            log::debug!("Resized to {}x{}", width, height);
            self.config.width = width; self.config.height = height;
            self.surface.configure(&self.device, &self.config);
            self.is_surface_configured = true;
            self.window.request_redraw();
            self.sprite_uniform.screen_size = [width as f32, height as f32];
            self.queue.write_buffer(&self.sprite_buffer, 0, bytemuck::bytes_of(&self.sprite_uniform));
        }
    }

    pub fn update(&mut self) -> bool {
        const SPEED: f32 = 8.0;
        const STOP_RADIUS: f32 = 16.0;

        let (mouse_x, mouse_y) = self.device_state.get_mouse().coords;
        let win_pos = self.window.inner_position().unwrap();
        let target_x = (mouse_x - win_pos.x) as f32;
        let target_y = (mouse_y - win_pos.y) as f32;

        let center_x = self.sprite_uniform.pos[0] + self.sprite_uniform.size[0] * 0.5;
        let center_y = self.sprite_uniform.pos[1] + self.sprite_uniform.size[1] * 0.5;

        let dx = target_x - center_x;
        let dy = target_y - center_y;
        let dist = dx.hypot(dy);

        if dist <= STOP_RADIUS {
            return false;
        }

        let step = SPEED.min(dist);
        self.sprite_uniform.pos[0] += (dx / dist) * step;
        self.sprite_uniform.pos[1] += (dy / dist) * step;

        self.queue.write_buffer(
            &self.sprite_buffer,
            0,
            bytemuck::bytes_of(&self.sprite_uniform),
        );

        true
    }

    pub fn render(&mut self) {

        if !self.is_surface_configured {
            return;
        }
        let (frame, reconfigure) = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => (frame, false), // if frame is good, don't reconfigure
            CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Occluded => {
                return;
            }
            CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return;
            }
            CurrentSurfaceTexture::Lost => {
                // you could recreate the devices and all resources
                // created with it here, but we'll just bail
                log::error!("Surface lost");
                return;
            }
            CurrentSurfaceTexture::Validation => {
                // Skip this frame
                return;
            }
        };

        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Render Encoder"),
        });

        {
            let mut render_pass =
                encoder.begin_render_pass(
                    &wgpu::RenderPassDescriptor {
                        label: Some("Render Pass"),
                        color_attachments: &
                            [Some(wgpu::RenderPassColorAttachment {
                                view: &view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(
                                        wgpu::Color::TRANSPARENT
                                    ),
                                    store: wgpu::StoreOp::Store,
                                },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
            });

            render_pass.set_pipeline(&self.render_pipeline);
            render_pass.set_bind_group(0, &self.diffuse_bind_group, &[]);
            render_pass.draw(0..6, 0..1);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);

        if reconfigure {
            self.surface.configure(&self.device, &self.config);
        }
    }
}

#[derive(Default)]
struct App {
    state: Option<State>,
}

impl ApplicationHandler for App {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {  // i only run my tick when the WaitUntil deadline expires
        if let StartCause::ResumeTimeReached { .. } = cause {
            if let Some(state) = &mut self.state {
                if state.update() {
                    state.window.request_redraw();
                    event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + TICK_INTERVAL)); // without re-arming, the timer fires once and stops.
                }
            }
        }


    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let mut attrs = Window::default_attributes()
            .with_transparent(true)
            .with_decorations(false)
            .with_visible(false) // starting off invisible so we avoid the window flashing white
            .with_window_level(winit::window::WindowLevel::AlwaysOnTop);

        if let Some(monitor) = event_loop.primary_monitor() {
            attrs = attrs
                .with_inner_size(monitor.size())
                .with_position(monitor.position());
        }

        let window = Arc::new(event_loop.create_window(attrs).unwrap());

        let mut state = pollster::block_on(State::new(window));

        state.render();
        state.window.set_visible(true);
        state.window.request_redraw();
        state.window.set_cursor_hittest(false).unwrap();

        self.state = Some(state);

        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + TICK_INTERVAL));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _window_id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                log::info!("Window closed!");
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                if let Some(state) = &mut self.state {
                    state.resize(new_size.width, new_size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(state) = &mut self.state {
                    state.render();
                }
            }
            _ => {}
        }
    }
}



fn main() {
    env_logger::init();
    let device_state = DeviceState::new();
    let mouse_pos = device_state.get_mouse();     // returns pub type MousePosition = (i32, i32); (x, y)
    log::info!("mouse pos: {:?}", mouse_pos);


    let event_loop = EventLoop::new().unwrap();

    let mut app = App::default();
    event_loop.run_app(&mut app).unwrap();
}
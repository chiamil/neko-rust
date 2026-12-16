use std::sync::Arc;
use wgpu::{Backends,
           CurrentSurfaceTexture};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop,
                 ControlFlow,
                 EventLoop},
    window::{Window,
             WindowId},
};

pub struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    is_surface_configured: bool,
}

impl State {
    pub async fn new(window: Arc<Window>) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: Backends::PRIMARY, // selects a renderer for each OS
            flags: Default::default(),
            memory_budget_thresholds: Default::default(),
            backend_options: Default::default(),
            display: None,
        });

        let surface = instance.create_surface(window.clone()).unwrap();

        let adapter = instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::None, // none just defaults to whatever gpu
            compatible_surface: Some(&surface), // makes sure were setting the adapter to work on the surface we just created
            ..Default::default() // sets rest to default
        }).await.unwrap();

        log::info!("Using the GPU adapter: {:?}", adapter.get_info().name);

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


        Self {
            window,
            surface,
            device,
            queue,
            config,
            is_surface_configured,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            log::debug!("Resized to {}x{}", width, height);
            self.config.width = width; self.config.height = height;
            self.surface.configure(&self.device, &self.config);
            self.is_surface_configured = true;
            self.window.request_redraw();
        }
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
            let _render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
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
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_transparent(true)
                        .with_decorations(false)
                        .with_visible(false), // starting off invisible so we avoid the window flashing white
                )
                .unwrap(),
        );

        let mut state = pollster::block_on(State::new(window));
        state.render();
        state.window.set_visible(true);
        self.state = Some(state);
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
    let event_loop = EventLoop::new().unwrap();
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = App::default();
    event_loop.run_app(&mut app).unwrap();
}
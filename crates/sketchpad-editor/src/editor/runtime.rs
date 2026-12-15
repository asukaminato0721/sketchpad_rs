use super::{Editor, PendingAction, mcp};
use crate::render::{GeometryRenderer, RenderPreferences};
use sketchpad_engine::document::Document;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct GraphicsState {
    window: Arc<Window>,
    title: String,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    size: PhysicalSize<u32>,
    ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    geometry: GeometryRenderer,
    next_animation_frame: Instant,
    next_ui_frame: Option<Instant>,
    first_frame_pending: bool,
    last_surface_issue: Option<&'static str>,
}

impl GraphicsState {
    fn new(event_loop: &ActiveEventLoop) -> Self {
        log::info!("Startup: create window");
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title("Sketchpad RS")
                        .with_inner_size(winit::dpi::LogicalSize::new(1100., 750.)),
                )
                .expect("window"),
        );
        log::info!(
            "Window created: size={:?}; scale={}",
            window.inner_size(),
            window.scale_factor()
        );
        // Give GLES the compositor connection up front.  Creating the default
        // instance without it can leave Vulkan as the only active backend on
        // software/Xvfb displays, even though a working GL adapter is present.
        let mut descriptor = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(
            event_loop.owned_display_handle(),
        ));
        // Intel Windows reports stopped inside Vulkan device creation, without
        // a Rust panic. Avoid that path by default. Apply environment settings
        // afterward so users can still select Vulkan or GL for diagnostics.
        if cfg!(windows) {
            descriptor.backends = wgpu::Backends::DX12;
        }
        let descriptor = descriptor.with_env();
        log::info!(
            "Startup: create graphics instance; backends={:?}; flags={:?}",
            descriptor.backends,
            descriptor.flags
        );
        let instance = wgpu::Instance::new(descriptor);
        log::info!("Startup: create surface");
        let surface = instance.create_surface(window.clone()).expect("surface");
        log::info!("Startup: request graphics adapter");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("graphics adapter");
        log::info!("Graphics adapter: {:?}", adapter.get_info());
        log::info!("Startup: request graphics device");
        log::logger().flush();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("graphics device");
        log::info!("Startup: graphics device created");
        device.set_device_lost_callback(|reason, message| {
            log::warn!("Graphics device lost: {reason:?}; {message}");
            log::logger().flush();
        });
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("surface config");
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
        {
            config.format = format;
        }
        log::info!("Startup: configure surface; {config:?}");
        surface.configure(&device, &config);

        log::info!("Startup: initialize interface");
        let ctx = egui::Context::default();
        super::chrome::apply_style(&ctx);
        let egui_state = egui_winit::State::new(
            ctx.clone(),
            ctx.viewport_id(),
            window.as_ref(),
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        log::info!("Startup: create interface renderer");
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            config.format,
            egui_wgpu::RendererOptions::default(),
        );
        log::info!("Startup: create geometry renderer");
        let msaa_samples = if adapter
            .get_texture_format_features(config.format)
            .flags
            .sample_count_supported(4)
        {
            4
        } else {
            1
        };
        let geometry = GeometryRenderer::new(&device, config.format, msaa_samples);
        log::info!("Startup: graphics initialized; waiting for first frame");
        window.request_redraw();

        Self {
            window,
            title: "Sketchpad RS".into(),
            surface,
            device,
            queue,
            config,
            size,
            ctx,
            egui_state,
            egui_renderer,
            geometry,
            next_animation_frame: Instant::now(),
            next_ui_frame: None,
            first_frame_pending: true,
            last_surface_issue: None,
        }
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.size = size;
        if size.width > 0 && size.height > 0 {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
        }
        self.window.request_redraw();
    }

    fn redraw(&mut self, editor: &mut Editor, event_loop: &ActiveEventLoop) {
        if self.size.width == 0 || self.size.height == 0 {
            return;
        }

        if self.first_frame_pending {
            log::info!("First frame: update document and load fonts");
        }
        editor.tick_animation_clock();
        editor.prune_faded_traces();
        let input = self.egui_state.take_egui_input(&self.window);
        editor.sync_document_fonts(&self.ctx);
        if self.first_frame_pending {
            log::info!("First frame: build interface");
        }
        let mut viewport = None;
        let mut output = self.ctx.run_ui(input, |ui| viewport = Some(editor.ui(ui)));
        let title = editor.window_title();
        if self.title != title {
            self.window.set_title(&title);
            self.title = title;
        }
        self.next_ui_frame = output
            .viewport_output
            .get(&self.ctx.viewport_id())
            .and_then(|viewport| Instant::now().checked_add(viewport.repaint_delay));
        if editor.exit_requested {
            event_loop.exit();
            return;
        }

        self.egui_state
            .handle_platform_output(&self.window, output.platform_output);
        let jobs = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let free_textures = output.textures_delta.free.clone();
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                self.egui_renderer
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        output.textures_delta.clear();

        if self.first_frame_pending {
            log::info!("First frame: acquire surface texture");
        }
        let texture = self.surface.get_current_texture();
        let issue = match &texture {
            wgpu::CurrentSurfaceTexture::Success(_) => None,
            wgpu::CurrentSurfaceTexture::Suboptimal(_) => Some("suboptimal"),
            wgpu::CurrentSurfaceTexture::Lost => Some("lost"),
            wgpu::CurrentSurfaceTexture::Outdated => Some("outdated"),
            wgpu::CurrentSurfaceTexture::Timeout => Some("timeout"),
            wgpu::CurrentSurfaceTexture::Occluded => Some("occluded"),
            wgpu::CurrentSurfaceTexture::Validation => Some("validation"),
        };
        if issue != self.last_surface_issue {
            log::info!("Surface status: {}", issue.unwrap_or("ready"));
            self.last_surface_issue = issue;
        }
        let frame = match texture {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.size.width, self.size.height],
            pixels_per_point: output.pixels_per_point,
        };
        let evaluated = editor.evaluated_document();
        if self.first_frame_pending {
            log::info!("First frame: render geometry");
        }
        self.geometry.render_evaluated(
            crate::render::RenderTarget {
                device: &self.device,
                queue: &self.queue,
                encoder: &mut encoder,
                view: &view,
                size: [self.size.width, self.size.height],
                pixels_per_point: output.pixels_per_point,
            },
            &evaluated,
            &viewport.expect("editor viewport"),
            &editor.trace_marks,
            RenderPreferences {
                background_color: editor.preferences.background_color,
                selection_color: editor.preferences.selection_color,
                trace_fade_seconds: editor
                    .preferences
                    .fade_traces
                    .then_some(editor.preferences.trace_fade_seconds.max(0.1)),
            },
        );
        let mut command_buffers = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &jobs,
            &screen,
        );
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("interface"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.egui_renderer.render(&mut pass, &jobs, &screen);
        }
        command_buffers.push(encoder.finish());
        if self.first_frame_pending {
            log::info!("First frame: submit and present");
        }
        self.queue.submit(command_buffers);
        self.window.pre_present_notify();
        self.queue.present(frame);
        if self.first_frame_pending {
            log::info!("First frame presented");
            self.first_frame_pending = false;
        }
        for id in &free_textures {
            self.egui_renderer.free_texture(id);
        }
    }

    fn about_to_wait(&mut self, editor: &Editor, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.next_ui_frame.is_some_and(|deadline| now >= deadline) {
            self.window.request_redraw();
            self.next_ui_frame = None;
        }

        let mut next_frame = self.next_ui_frame;
        if editor.preferences.fade_traces && !editor.trace_marks.is_empty()
            || (!editor.animations.is_empty() && !editor.animation_paused)
            || !editor.movements.is_empty()
            || !editor.presentations.is_empty()
        {
            if now >= self.next_animation_frame {
                self.window.request_redraw();
                self.next_animation_frame = now + Duration::from_millis(16);
            }
            next_frame = Some(next_frame.map_or(self.next_animation_frame, |deadline| {
                deadline.min(self.next_animation_frame)
            }));
        } else {
            self.next_animation_frame = now;
        }
        event_loop.set_control_flow(next_frame.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

impl Editor {
    fn window_title(&self) -> String {
        self.language.activate();
        let name = self
            .doc
            .path
            .as_deref()
            .and_then(std::path::Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| super::i18n::tr(self.untitled_name));
        format!(
            "{}{name} — Sketchpad RS",
            if self.doc.dirty { "*" } else { "" }
        )
    }
}

struct Application {
    editor: Editor,
    graphics: Option<GraphicsState>,
}

impl ApplicationHandler<mcp::Event> for Application {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: mcp::Event) {
        match event {
            mcp::Event::Call { call, reply } => {
                let _ = reply.send(self.editor.mcp_call(call));
            }
            mcp::Event::Disconnected => {
                log::info!("MCP input disconnected");
                if self.editor.doc.dirty {
                    self.editor.pending_action = Some(PendingAction::Quit);
                } else {
                    event_loop.exit();
                }
            }
        }
        if let Some(graphics) = &self.graphics {
            graphics.window.request_redraw();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        log::info!("Application resumed");
        if self.graphics.is_none() {
            self.graphics = Some(GraphicsState::new(event_loop));
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        log::info!("Application suspended");
        self.editor.image_textures.clear();
        self.editor.print_preview_texture = None;
        self.graphics = None;
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(graphics) = &mut self.graphics else {
            return;
        };
        if window_id != graphics.window.id() {
            return;
        }

        let response = graphics
            .egui_state
            .on_window_event(&graphics.window, &event);
        match event {
            WindowEvent::CloseRequested => {
                log::info!(
                    "Window close requested; unsaved_changes={}",
                    self.editor.doc.dirty
                );
                if self.editor.doc.dirty {
                    self.editor.pending_action = Some(PendingAction::Quit);
                    graphics.window.request_redraw();
                } else {
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(size) => graphics.resize(size),
            WindowEvent::RedrawRequested => graphics.redraw(&mut self.editor, event_loop),
            WindowEvent::CursorMoved { .. } => {
                if response.repaint
                    || self.editor.dragging.is_some()
                    || self.editor.pending.is_some()
                    || self.editor.custom_tool_path_start.is_some()
                {
                    graphics.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::Ime(_)
            | WindowEvent::Focused(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Occluded(false) => {
                graphics.window.request_redraw();
            }
            _ => {
                if response.repaint {
                    graphics.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(graphics) = &mut self.graphics {
            graphics.about_to_wait(&self.editor, event_loop);
        }
    }
}

pub(crate) fn run() {
    let mut mcp_enabled = false;
    let mut source = None;
    let mut positional = false;
    for arg in std::env::args_os().skip(1) {
        if !positional && arg == "--" {
            positional = true;
        } else if !positional && arg == "--mcp" {
            mcp_enabled = true;
        } else if !positional && (arg == "--help" || arg == "-h") {
            eprintln!(
                "Usage: sketchpad_rs [--mcp] [--demo | FILE.gsp]\n--mcp: Serve MCP over stdin/stdout for this editor window."
            );
            return;
        } else if source.is_none()
            && (positional || arg == "--demo" || !arg.to_string_lossy().starts_with('-'))
        {
            source = Some(PathBuf::from(arg));
        } else {
            eprintln!(
                "Invalid argument: {}. Use --help for usage.",
                arg.to_string_lossy()
            );
            return;
        }
    }
    log::info!("Startup: load document; source={source:?}; mcp={mcp_enabled}");
    let (doc, untitled_name) = match source {
        Some(path) if path.as_os_str() == "--demo" => {
            match sketchpad_engine::demo::geometry_document(sketchpad_engine::demo::GEOMETRY_STEPS)
            {
                Ok(document) => (document, "Demo"),
                Err(error) => {
                    log::error!("Could not create the built-in demo: {error}");
                    (Document::new(), "Untitled")
                }
            }
        }
        Some(path) => match Document::open(&path) {
            Ok(document) => (document, "Untitled"),
            Err(error) => {
                log::error!("Could not open {}: {error}", path.display());
                (Document::new(), "Untitled")
            }
        },
        None => (Document::new(), "Untitled"),
    };
    log::info!("Startup: create event loop");
    let event_loop = EventLoop::<mcp::Event>::with_user_event()
        .build()
        .expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    if mcp_enabled {
        mcp::start(event_loop.create_proxy());
    }
    log::info!("Startup: initialize editor");
    let mut editor = Editor::new(doc);
    editor.language = super::i18n::Language::load();
    editor.load_persisted_preferences();
    editor.untitled_name = untitled_name;
    let mut application = Application {
        editor,
        graphics: None,
    };
    log::info!("Startup: run event loop");
    event_loop
        .run_app(&mut application)
        .expect("window application");
}

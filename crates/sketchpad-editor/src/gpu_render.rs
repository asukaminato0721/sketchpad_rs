//! GPU geometry renderer (wgpu pipeline, indexed vertex/index buffer reuse, 4x MSAA).

use super::*;
use std::sync::OnceLock;

fn unit_disk_20() -> &'static [(f32, f32); 20] {
    static TABLE: OnceLock<[(f32, f32); 20]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let a = i as f32 * std::f32::consts::TAU / 20.0;
            let (sin, cos) = a.sin_cos();
            (cos, sin)
        })
    })
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_to_linear_f64(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    color: [f32; 4],
}

struct Mesh<'a> {
    vertices: &'a mut Vec<Vertex>,
    indices: &'a mut Vec<u32>,
    scale_x: f32,
    scale_y: f32,
    is_srgb: bool,
}
impl Mesh<'_> {
    fn locus_strokes(
        &mut self,
        vp: &Viewport,
        samples: &[crate::document::LocusStroke],
        selection_color: Option<[f32; 4]>,
        alpha: f32,
    ) {
        for (sample, line, color) in samples.iter().filter_map(|sample| match sample.style {
            VisualStyle::Stroke { line, color } => Some((sample, line, color)),
            _ => None,
        }) {
            if let Some((a, b)) = clipped_line(
                vp.screen(sample.start),
                vp.screen(sample.end),
                sample.mode,
                vp.rect,
            ) {
                self.styled_path(
                    &[a, b],
                    false,
                    line,
                    selection_color.unwrap_or_else(|| rgba(color, alpha)),
                );
            }
        }
    }
    #[inline]
    fn linear_color(&self, c: [f32; 4]) -> [f32; 4] {
        if self.is_srgb {
            [
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
                c[3],
            ]
        } else {
            c
        }
    }
    #[inline]
    fn v_linear(&self, p: Pos2, color: [f32; 4]) -> Vertex {
        Vertex {
            pos: [p.x * self.scale_x - 1., 1. - p.y * self.scale_y],
            color,
        }
    }
    fn tri(&mut self, a: Pos2, b: Pos2, c: Pos2, col: [f32; 4]) {
        let color = self.linear_color(col);
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&[
            self.v_linear(a, color),
            self.v_linear(b, color),
            self.v_linear(c, color),
        ]);
        self.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    fn line_linear(&mut self, a: Pos2, b: Pos2, w: f32, color: [f32; 4]) {
        let d = b - a;
        let n = d.length();
        if n < 0.01 {
            return;
        }
        let off = egui::vec2(-d.y / n, d.x / n) * (w * 0.5);
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&[
            self.v_linear(a + off, color),
            self.v_linear(b + off, color),
            self.v_linear(b - off, color),
            self.v_linear(a - off, color),
        ]);
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    fn line(&mut self, a: Pos2, b: Pos2, w: f32, col: [f32; 4]) {
        let color = self.linear_color(col);
        self.line_linear(a, b, w, color);
    }
    fn styled_path(
        &mut self,
        points: &[Pos2],
        closed: bool,
        style: SegmentLineStyle,
        color: [f32; 4],
    ) {
        if points.len() < 2 {
            return;
        }
        let width = line_width(style.width);
        let linear = self.linear_color(color);
        if style.pattern == LinePattern::Solid {
            for pair in points.windows(2) {
                self.line_linear(pair[0], pair[1], width, linear);
            }
            if closed {
                self.line_linear(points[points.len() - 1], points[0], width, linear);
            }
            return;
        }
        let mut total: f32 = points
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .sum();
        if closed {
            total += points[points.len() - 1].distance(points[0]);
        }
        let scale = (total / 20_000.).max(1.);
        let (on, off) = match style.pattern {
            LinePattern::Dashed => (9. * scale, 6. * scale),
            LinePattern::Dotted => (2. * scale, 5. * scale),
            LinePattern::Solid => unreachable!(),
        };
        let cycle = on + off;
        let mut traveled = 0.;
        let mut emit_dashed_edge = |a: Pos2, b: Pos2| {
            let delta = b - a;
            let length = delta.length();
            if length < 0.01 {
                return;
            }
            let mut along = 0.;
            while along < length - 0.001 {
                let phase = (traveled + along) % cycle;
                let step = (if phase < on {
                    on - phase
                } else {
                    cycle - phase
                })
                .min(length - along)
                .max(0.001);
                if phase < on {
                    self.line_linear(
                        a + delta * (along / length),
                        a + delta * ((along + step) / length),
                        width,
                        linear,
                    );
                }
                along += step;
            }
            traveled += length;
        };
        for pair in points.windows(2) {
            emit_dashed_edge(pair[0], pair[1]);
        }
        if closed {
            emit_dashed_edge(points[points.len() - 1], points[0]);
        }
    }
    fn circle(
        &mut self,
        center: Pos2,
        radius: f32,
        style: SegmentLineStyle,
        color: [f32; 4],
        segments: Option<usize>,
    ) {
        if !(radius > 0.5 && radius < 100_000.) {
            return;
        }
        let n = segments.unwrap_or_else(|| ((radius * 0.45) as usize).clamp(32, 256));
        let (sin_step, cos_step) = (std::f32::consts::TAU / n as f32).sin_cos();
        if style.pattern == LinePattern::Solid {
            let width = line_width(style.width);
            let linear = self.linear_color(color);
            self.vertices.reserve(n * 4);
            self.indices.reserve(n * 6);
            let (mut ux, mut uy) = (1.0f32, 0.0f32);
            let start = center + egui::vec2(radius, 0.0);
            let mut prev = start;
            for step in 1..=n {
                let next = if step == n {
                    start
                } else {
                    let nx = ux * cos_step - uy * sin_step;
                    let ny = ux * sin_step + uy * cos_step;
                    ux = nx;
                    uy = ny;
                    center + egui::vec2(ux * radius, uy * radius)
                };
                self.line_linear(prev, next, width, linear);
                prev = next;
            }
            return;
        }
        let mut points = Vec::with_capacity(n);
        let (mut ux, mut uy) = (1.0f32, 0.0f32);
        for _ in 0..n {
            points.push(center + egui::vec2(ux * radius, uy * radius));
            let nx = ux * cos_step - uy * sin_step;
            let ny = ux * sin_step + uy * cos_step;
            ux = nx;
            uy = ny;
        }
        self.styled_path(&points, true, style, color);
    }
    fn disk(&mut self, p: Pos2, r: f32, col: [f32; 4]) {
        const SEGMENTS: u32 = 20;
        let color = self.linear_color(col);
        let center_idx = self.vertices.len() as u32;
        self.vertices.reserve(SEGMENTS as usize + 1);
        self.indices.reserve(SEGMENTS as usize * 3);
        self.vertices.push(self.v_linear(p, color));
        for &(cos, sin) in unit_disk_20() {
            self.vertices
                .push(self.v_linear(p + egui::vec2(cos * r, sin * r), color));
        }
        for i in 0..SEGMENTS {
            let next = (i + 1) % SEGMENTS;
            self.indices.extend_from_slice(&[
                center_idx,
                center_idx + 1 + i,
                center_idx + 1 + next,
            ]);
        }
    }
    fn polygon(&mut self, points: &[Pos2], fill: [f32; 4]) {
        let triangles = polygon_triangles(points);
        if triangles.is_empty() {
            return;
        }
        let color = self.linear_color(fill);
        let base = self.vertices.len() as u32;
        self.vertices.reserve(points.len());
        self.indices.reserve(triangles.len() * 3);
        for &point in points {
            self.vertices.push(self.v_linear(point, color));
        }
        for [a, b, c] in triangles {
            self.indices
                .extend_from_slice(&[base + a as u32, base + b as u32, base + c as u32]);
        }
    }
}

fn upload_growable_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    slot: &mut Option<(wgpu::Buffer, usize)>,
    label: &'static str,
    usage: wgpu::BufferUsages,
    bytes: &[u8],
) {
    if slot.as_ref().is_none_or(|(_, cap)| *cap < bytes.len()) {
        let cap = bytes.len().next_power_of_two().max(4096);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: cap as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        *slot = Some((buffer, cap));
    }
    if let Some((buffer, _)) = slot {
        queue.write_buffer(buffer, 0, bytes);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ViewportCacheKey {
    vp_rect: [u32; 4],
    vp_scale: u32,
    vp_center: [u64; 2],
    size: [u32; 2],
    ppp: u32,
}

impl ViewportCacheKey {
    fn from_frame(vp: &Viewport, size: [u32; 2], ppp: f32) -> Self {
        Self {
            vp_rect: [
                vp.rect.min.x.to_bits(),
                vp.rect.min.y.to_bits(),
                vp.rect.max.x.to_bits(),
                vp.rect.max.y.to_bits(),
            ],
            vp_scale: vp.scale.to_bits(),
            vp_center: [vp.center.x.to_bits(), vp.center.y.to_bits()],
            size,
            ppp: ppp.to_bits(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MeshCacheKey {
    viewport: ViewportCacheKey,
    selection_color: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TraceCacheKey {
    viewport: ViewportCacheKey,
    count: usize,
    first_at: Option<std::time::Instant>,
    last_at: Option<std::time::Instant>,
}

impl TraceCacheKey {
    fn from_traces(
        viewport: ViewportCacheKey,
        traces: &[TraceSample],
        fade_seconds: Option<f32>,
    ) -> Option<Self> {
        fade_seconds.is_none().then(|| Self {
            viewport,
            count: traces.len(),
            first_at: traces.first().map(|sample| sample.created_at),
            last_at: traces.last().map(|sample| sample.created_at),
        })
    }
}

#[derive(Default)]
struct GpuLayer {
    vertex_buffer: Option<(wgpu::Buffer, usize)>,
    index_buffer: Option<(wgpu::Buffer, usize)>,
    index_count: u32,
}

impl GpuLayer {
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertex_label: &'static str,
        index_label: &'static str,
        vertices: &[Vertex],
        indices: &[u32],
    ) {
        self.index_count = indices.len() as u32;
        if !vertices.is_empty() && !indices.is_empty() {
            upload_growable_buffer(
                device,
                queue,
                &mut self.vertex_buffer,
                vertex_label,
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(vertices),
            );
            upload_growable_buffer(
                device,
                queue,
                &mut self.index_buffer,
                index_label,
                wgpu::BufferUsages::INDEX,
                bytemuck::cast_slice(indices),
            );
        }
    }

    fn clear(&mut self) {
        self.index_count = 0;
    }

    fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.index_count > 0
            && let (Some((vbuf, _)), Some((ibuf, _))) = (&self.vertex_buffer, &self.index_buffer)
        {
            pass.set_vertex_buffer(0, vbuf.slice(..));
            pass.set_index_buffer(ibuf.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
    }
}

pub struct GeometryRenderer {
    pipeline: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    sample_count: u32,
    msaa_target: Option<(wgpu::TextureView, [u32; 2])>,
    grid_layer: GpuLayer,
    trace_layer: GpuLayer,
    scene_layer: GpuLayer,
    scratch_vertices: Vec<Vertex>,
    scratch_indices: Vec<u32>,
    screen_scratch: Vec<Pos2>,
    cached_doc: Option<std::sync::Arc<crate::document::EvaluatedDocument>>,
    cached_key: Option<MeshCacheKey>,
    cached_trace_key: Option<TraceCacheKey>,
}

pub struct RenderTarget<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub view: &'a wgpu::TextureView,
    pub size: [u32; 2],
    pub pixels_per_point: f32,
}

pub struct RenderPreferences {
    pub background_color: [u8; 3],
    pub selection_color: [u8; 3],
    pub trace_fade_seconds: Option<f32>,
}

impl GeometryRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, sample_count: u32) -> Self {
        let sample_count = if sample_count >= 4 { 4 } else { 1 };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sketch geometry"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sketch geometry"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 8,
                            shader_location: 1,
                        },
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            format,
            sample_count,
            msaa_target: None,
            grid_layer: GpuLayer::default(),
            trace_layer: GpuLayer::default(),
            scene_layer: GpuLayer::default(),
            scratch_vertices: Vec::new(),
            scratch_indices: Vec::new(),
            screen_scratch: Vec::new(),
            cached_doc: None,
            cached_key: None,
            cached_trace_key: None,
        }
    }
    pub fn render(
        &mut self,
        target: RenderTarget<'_>,
        doc: &Document,
        vp: &Viewport,
        traces: &[TraceSample],
        preferences: RenderPreferences,
    ) {
        let evaluated = std::sync::Arc::new(doc.evaluated());
        self.render_evaluated(target, &evaluated, vp, traces, preferences);
    }

    pub fn render_evaluated(
        &mut self,
        target: RenderTarget<'_>,
        doc: &std::sync::Arc<crate::document::EvaluatedDocument>,
        vp: &Viewport,
        traces: &[TraceSample],
        preferences: RenderPreferences,
    ) {
        let RenderTarget {
            device,
            queue,
            encoder,
            view,
            size,
            pixels_per_point: ppp,
        } = target;
        let viewport_key = ViewportCacheKey::from_frame(vp, size, ppp);
        let cache_key = MeshCacheKey {
            viewport: viewport_key,
            selection_color: preferences.selection_color,
        };
        let scale_x = 2.0 * ppp / size[0] as f32;
        let scale_y = 2.0 * ppp / size[1] as f32;
        let is_srgb = self.format.is_srgb();

        let scene_cache_hit = self
            .cached_doc
            .as_ref()
            .is_some_and(|cached| std::sync::Arc::ptr_eq(cached, doc))
            && self.cached_key.as_ref() == Some(&cache_key);
        if !scene_cache_hit {
            doc.prepare_locus_strokes(384);
            self.scratch_vertices.clear();
            self.scratch_indices.clear();
            let mut mesh = Mesh {
                vertices: &mut self.scratch_vertices,
                indices: &mut self.scratch_indices,
                scale_x,
                scale_y,
                is_srgb,
            };
            Self::build_grid_mesh(&mut mesh, doc, vp, &preferences);
            self.grid_layer.upload(
                device,
                queue,
                "sketch grid vertices",
                "sketch grid indices",
                &self.scratch_vertices,
                &self.scratch_indices,
            );

            self.scratch_vertices.clear();
            self.scratch_indices.clear();
            let mut mesh = Mesh {
                vertices: &mut self.scratch_vertices,
                indices: &mut self.scratch_indices,
                scale_x,
                scale_y,
                is_srgb,
            };
            Self::build_scene_mesh(&mut mesh, &mut self.screen_scratch, doc, vp, &preferences);
            self.scene_layer.upload(
                device,
                queue,
                "sketch scene vertices",
                "sketch scene indices",
                &self.scratch_vertices,
                &self.scratch_indices,
            );

            self.cached_doc = Some(std::sync::Arc::clone(doc));
            self.cached_key = Some(cache_key);
        }

        if traces.is_empty() {
            self.trace_layer.clear();
            self.cached_trace_key = None;
        } else {
            let trace_key =
                TraceCacheKey::from_traces(viewport_key, traces, preferences.trace_fade_seconds);
            let trace_cache_hit = trace_key.is_some() && self.cached_trace_key == trace_key;
            if !trace_cache_hit {
                self.scratch_vertices.clear();
                self.scratch_indices.clear();
                let mut mesh = Mesh {
                    vertices: &mut self.scratch_vertices,
                    indices: &mut self.scratch_indices,
                    scale_x,
                    scale_y,
                    is_srgb,
                };
                Self::build_trace_mesh(
                    &mut mesh,
                    &mut self.screen_scratch,
                    vp,
                    traces,
                    &preferences,
                );
                self.trace_layer.upload(
                    device,
                    queue,
                    "sketch trace vertices",
                    "sketch trace indices",
                    &self.scratch_vertices,
                    &self.scratch_indices,
                );
                self.cached_trace_key = trace_key;
            }
        }
        let bg = if self.format.is_srgb() {
            wgpu::Color {
                r: srgb_to_linear_f64(f64::from(preferences.background_color[0]) / 255.),
                g: srgb_to_linear_f64(f64::from(preferences.background_color[1]) / 255.),
                b: srgb_to_linear_f64(f64::from(preferences.background_color[2]) / 255.),
                a: 1.,
            }
        } else {
            wgpu::Color {
                r: f64::from(preferences.background_color[0]) / 255.,
                g: f64::from(preferences.background_color[1]) / 255.,
                b: f64::from(preferences.background_color[2]) / 255.,
                a: 1.,
            }
        };
        if self.sample_count > 1 {
            let needs_msaa = self
                .msaa_target
                .as_ref()
                .is_none_or(|(_, cached_size)| *cached_size != size);
            if needs_msaa {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("sketch msaa"),
                    size: wgpu::Extent3d {
                        width: size[0].max(1),
                        height: size[1].max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: self.sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                self.msaa_target = Some((texture.create_view(&Default::default()), size));
            }
        }
        let (color_view, resolve_target, store_op) = if let Some((msaa_view, _)) = &self.msaa_target
        {
            (msaa_view, Some(view), wgpu::StoreOp::Discard)
        } else {
            (view, None, wgpu::StoreOp::Store)
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sketch"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(bg),
                    store: store_op,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        let has_any_geometry = self.grid_layer.index_count > 0
            || self.trace_layer.index_count > 0
            || self.scene_layer.index_count > 0;
        if has_any_geometry {
            let x = (vp.rect.min.x * ppp).max(0.) as u32;
            let y = (vp.rect.min.y * ppp).max(0.) as u32;
            let right = (vp.rect.max.x * ppp).min(size[0] as f32) as u32;
            let bottom = (vp.rect.max.y * ppp).min(size[1] as f32) as u32;
            if right > x && bottom > y {
                pass.set_scissor_rect(x, y, right - x, bottom - y);
                pass.set_pipeline(&self.pipeline);
                self.grid_layer.draw(&mut pass);
                self.trace_layer.draw(&mut pass);
                self.scene_layer.draw(&mut pass);
            }
        }
    }

    fn build_grid_mesh(
        mesh: &mut Mesh,
        doc: &crate::document::EvaluatedDocument,
        vp: &Viewport,
        preferences: &RenderPreferences,
    ) {
        let dark = [0.14, 0.18, 0.24, 1.];
        let selected = [
            f32::from(preferences.selection_color[0]) / 255.,
            f32::from(preferences.selection_color[1]) / 255.,
            f32::from(preferences.selection_color[2]) / 255.,
            1.,
        ];
        let grid = grid_geometry(doc, vp);
        for point in grid.dots {
            mesh.line(
                point + egui::vec2(-1., 0.),
                point + egui::vec2(1., 0.),
                2.,
                [0.78, 0.83, 0.88, 1.],
            );
        }
        for (a, b) in grid.lines {
            mesh.line(a, b, 1., [0.78, 0.83, 0.88, 1.]);
        }
        for path in grid.polar_paths {
            for pair in path.windows(2) {
                mesh.line(pair[0], pair[1], 1., [0.78, 0.83, 0.88, 1.]);
            }
        }
        let selected_grid = selected;
        for point in grid.selected_dots {
            mesh.line(
                point + egui::vec2(-1.5, 0.),
                point + egui::vec2(1.5, 0.),
                2.,
                selected_grid,
            );
        }
        for (a, b) in grid.selected_lines {
            mesh.line(a, b, 1.5, selected_grid);
        }
        for path in grid.selected_polar_paths {
            for pair in path.windows(2) {
                mesh.line(pair[0], pair[1], 1.5, selected_grid);
            }
        }
        for (a, b, is_selected) in defined_axis_annotations(doc, vp).0 {
            mesh.line(a, b, 1., if is_selected { selected } else { dark });
        }
    }

    fn build_trace_mesh(
        mesh: &mut Mesh,
        screen: &mut Vec<Pos2>,
        vp: &Viewport,
        traces: &[TraceSample],
        preferences: &RenderPreferences,
    ) {
        let trace_now = std::time::Instant::now();
        for (sample, alpha) in traces.iter().filter_map(|sample| {
            let alpha = preferences.trace_fade_seconds.map_or(1., |seconds| {
                (1. - trace_now.duration_since(sample.created_at).as_secs_f32() / seconds)
                    .clamp(0., 1.)
            });
            (alpha > 0.).then_some((sample, alpha))
        }) {
            match &sample.mark {
                TraceMark::Point(point, color) => {
                    mesh.disk(vp.screen(*point), 2., rgba(*color, alpha));
                }
                TraceMark::Strokes(strokes) => {
                    mesh.locus_strokes(vp, strokes, None, alpha);
                }
                TraceMark::Straight(a, b, mode, color) => {
                    if let Some((a, b)) = clipped_line(vp.screen(*a), vp.screen(*b), *mode, vp.rect)
                    {
                        mesh.line(a, b, 1., rgba(*color, alpha));
                    }
                }
                TraceMark::Circle(center, radius, color) => {
                    mesh.circle(
                        vp.screen(*center),
                        (*radius as f32 * vp.scale).abs(),
                        SegmentLineStyle {
                            width: LineWidth::Hairline,
                            pattern: LinePattern::Solid,
                        },
                        rgba(*color, alpha),
                        Some(64),
                    );
                }
                TraceMark::Arc(points, color) => {
                    screen.clear();
                    screen.extend(points.iter().map(|point| vp.screen(*point)));
                    mesh.styled_path(
                        screen,
                        false,
                        SegmentLineStyle {
                            width: LineWidth::Hairline,
                            pattern: LinePattern::Solid,
                        },
                        rgba(*color, alpha),
                    );
                }
                TraceMark::Polygon(points, color) => {
                    screen.clear();
                    screen.extend(points.iter().map(|point| vp.screen(*point)));
                    mesh.polygon(screen, rgba(*color, 0.025 * alpha));
                }
            }
        }
    }

    fn build_scene_mesh(
        mesh: &mut Mesh,
        screen: &mut Vec<Pos2>,
        doc: &crate::document::EvaluatedDocument,
        vp: &Viewport,
        preferences: &RenderPreferences,
    ) {
        let dark = [0.14, 0.18, 0.24, 1.];
        let blue = [0.09, 0.42, 0.84, 1.];
        let selected = [
            f32::from(preferences.selection_color[0]) / 255.,
            f32::from(preferences.selection_color[1]) / 255.,
            f32::from(preferences.selection_color[2]) / 255.,
            1.,
        ];
        // Draw paths first and points last.
        let mut polygon_fills = ordered_region_fills(doc).into_iter();
        for o in doc.objects().iter().filter(|o| doc.is_displayed(o.id)) {
            let is_selected = doc.selected.contains(&o.id)
                || matches!(o.kind,Kind::IterationBinding(_,parent) if doc.selected.contains(&parent));
            let col = if is_selected {
                selected
            } else {
                match doc.effective_visual_style(o.id) {
                    Some(VisualStyle::Stroke { color, .. }) => rgba(color, 1.),
                    _ => dark,
                }
            };
            let stroke = match doc.effective_visual_style(o.id) {
                Some(VisualStyle::Stroke { line, .. }) => line,
                _ => SegmentLineStyle {
                    width: LineWidth::Medium,
                    pattern: LinePattern::Solid,
                },
            };
            if let Some((a, b, mode)) = doc.line_points(o.id)
                && let Some((a, b)) = clipped_line(vp.screen(a), vp.screen(b), mode, vp.rect)
            {
                mesh.styled_path(&[a, b], false, stroke, col);
            }
            if let Some(polygons) = doc.colorized_polygon_iteration_images(o.id) {
                let opacity = match doc.effective_visual_style(o.id) {
                    Some(VisualStyle::Polygon { opacity, .. }) => opacity,
                    _ => 32767,
                };
                for (points, color) in polygons {
                    screen.clear();
                    screen.extend(points.into_iter().map(|p| vp.screen(p)));
                    mesh.polygon(
                        screen,
                        if is_selected {
                            [
                                selected[0],
                                selected[1],
                                selected[2],
                                f32::from(opacity) / 65535.,
                            ]
                        } else {
                            rgba(color, f32::from(opacity) / 65535.)
                        },
                    );
                }
            } else if let Some(polygons) = doc.polygon_iteration_images(o.id) {
                let (color, opacity) = match doc.effective_visual_style(o.id) {
                    Some(VisualStyle::Polygon { color, opacity }) => (color, opacity),
                    _ => (
                        RgbColor {
                            red: 255,
                            green: 128,
                            blue: 0,
                        },
                        32767,
                    ),
                };
                for (points, paths) in polygons {
                    screen.clear();
                    screen.extend(points.into_iter().map(|p| vp.screen(p)));
                    mesh.polygon(
                        screen,
                        if is_selected {
                            [
                                selected[0],
                                selected[1],
                                selected[2],
                                repeated_polygon_opacity(opacity, paths),
                            ]
                        } else {
                            rgba(color, repeated_polygon_opacity(opacity, paths))
                        },
                    );
                }
            }
            if let Some(disks) = doc.colorized_disk_iteration_images(o.id) {
                let opacity = match doc.effective_visual_style(o.id) {
                    Some(VisualStyle::Polygon { opacity, .. }) => opacity,
                    _ => 32767,
                };
                for (center, radius, color) in disks {
                    let r = (radius as f32 * vp.scale).abs();
                    if r > 0.5 && r < 100000. {
                        mesh.disk(
                            vp.screen(center),
                            r,
                            if is_selected {
                                [
                                    selected[0],
                                    selected[1],
                                    selected[2],
                                    f32::from(opacity) / 65535.,
                                ]
                            } else {
                                rgba(color, f32::from(opacity) / 65535.)
                            },
                        );
                    }
                }
            }
            if let Some(segments) = doc.branch_segment_iteration_images(o.id) {
                for (a, b) in segments {
                    if let Some((a, b)) =
                        clipped_line(vp.screen(a), vp.screen(b), LineMode::Segment, vp.rect)
                    {
                        mesh.styled_path(&[a, b], false, stroke, col);
                    }
                }
            }
            if let Some(circles) = doc.circle_iteration_images(o.id) {
                for (center, radius) in circles {
                    mesh.circle(
                        vp.screen(center),
                        (radius as f32 * vp.scale).abs(),
                        stroke,
                        col,
                        None,
                    );
                }
            }
            if let Some(segments) = doc.segment_iteration_images(o.id) {
                for (start, end) in segments {
                    if let Some((a, b)) =
                        clipped_line(vp.screen(start), vp.screen(end), LineMode::Segment, vp.rect)
                    {
                        mesh.styled_path(&[a, b], false, stroke, col);
                    }
                }
            }
            if let Some(lines) = doc.line_iteration_images(o.id) {
                for (start, end) in lines {
                    if let Some((a, b)) =
                        clipped_line(vp.screen(start), vp.screen(end), LineMode::Line, vp.rect)
                    {
                        mesh.styled_path(&[a, b], false, stroke, col);
                    }
                }
            }
            if let Some(arcs) = doc.arc_iteration_images(o.id, 96) {
                for points in arcs {
                    screen.clear();
                    screen.extend(points.into_iter().map(|p| vp.screen(p)));
                    mesh.styled_path(screen, false, stroke, col);
                }
            }
            if let Some(rays) = doc.ray_iteration_images(o.id) {
                for (start, through) in rays {
                    if let Some((a, b)) =
                        clipped_line(vp.screen(start), vp.screen(through), LineMode::Ray, vp.rect)
                    {
                        mesh.styled_path(&[a, b], false, stroke, col);
                    }
                }
            }
            if let Some(strokes) = doc
                .locus_styled_strokes(o.id, 384)
                .or_else(|| doc.mapped_collection_strokes(o.id, 384))
                .or_else(|| doc.sampled_mapped_styled_strokes(o.id, 384))
            {
                mesh.locus_strokes(vp, &strokes, is_selected.then_some(selected), 1.);
            } else if let Some(surfaces) = doc
                .mapped_collection_surfaces(o.id, 384)
                .or_else(|| doc.locus_surfaces(o.id, 384))
            {
                for surface in surfaces {
                    let fill = if doc.selected.contains(&o.id) {
                        [1., 0., 1., 0.18]
                    } else {
                        match surface.style {
                            VisualStyle::Polygon { color, opacity } => {
                                rgba(color, f32::from(opacity) / 65535.)
                            }
                            _ => unreachable!(),
                        }
                    };
                    screen.clear();
                    screen.extend(surface.points.into_iter().map(|point| vp.screen(point)));
                    mesh.polygon(screen, fill);
                }
            } else if let Some(points) = doc.plot_sample_points(o.id, 384) {
                let radius = line_width(stroke.width).max(1.5);
                for point in points {
                    mesh.disk(vp.screen(point), radius, col);
                }
            } else if let Some(segments) = doc
                .function_plot_segments(o.id, 384)
                .or_else(|| doc.parametric_plot_segments(o.id, 384))
                .map(|segments| {
                    segments
                        .into_iter()
                        .map(|(start, end)| (start, end, LineMode::Segment))
                        .collect::<Vec<_>>()
                })
                .or_else(|| doc.locus_strokes(o.id, 384))
                .or_else(|| doc.sampled_mapped_strokes(o.id, 384))
            {
                if matches!(
                    doc.effective_visual_style(o.id),
                    Some(VisualStyle::Stroke { .. })
                ) {
                    for path in curve_screen_paths(vp, &segments) {
                        mesh.styled_path(&path, false, stroke, col);
                    }
                } else {
                    for &(start, end, mode) in &segments {
                        if let Some((a, b)) =
                            clipped_line(vp.screen(start), vp.screen(end), mode, vp.rect)
                        {
                            mesh.line(
                                a,
                                b,
                                2.,
                                if doc.selected.contains(&o.id) {
                                    selected
                                } else {
                                    [0.70, 0.23, 0.60, 1.]
                                },
                            );
                        }
                    }
                }
                for (tip, wing) in plot_arrow_segments(doc, vp, o.id, &segments) {
                    mesh.line(tip, wing, line_width(stroke.width), col);
                }
            }
            match o.kind {
                ref kind if kind.is_circle() => {
                    if let Some((a, radius)) = doc.circle_points(o.id) {
                        mesh.circle(
                            vp.screen(a),
                            (radius as f32 * vp.scale).abs(),
                            stroke,
                            col,
                            None,
                        );
                    }
                }
                ref kind if kind.is_arc() => {
                    if let Some(points) = doc.arc_points(o.id, 128) {
                        screen.clear();
                        screen.extend(points.into_iter().map(|point| vp.screen(point)));
                        mesh.styled_path(screen, false, stroke, col);
                    }
                }
                Kind::AngleMarker(..)
                | Kind::SignedAngleValue(..)
                | Kind::PolarAngleValue(..)
                | Kind::VertexAngleValue(..) => {
                    if let Some(marker) = doc.angle_marker_geometry(o.id) {
                        screen.clear();
                        screen.extend(marker.sector.into_iter().map(|point| vp.screen(point)));
                        mesh.polygon(
                            screen,
                            [
                                col[0],
                                col[1],
                                col[2],
                                f32::from(o.angle_marker_style.unwrap().opacity) / 65535.,
                            ],
                        );
                        for path in marker.strokes {
                            screen.clear();
                            screen.extend(path.into_iter().map(|point| vp.screen(point)));
                            mesh.styled_path(screen, false, stroke, col);
                        }
                        for arrow in marker.arrows {
                            mesh.tri(
                                vp.screen(arrow[0]),
                                vp.screen(arrow[1]),
                                vp.screen(arrow[2]),
                                col,
                            );
                        }
                    }
                }
                Kind::SegmentMarker { .. } | Kind::SegmentArrow { .. } => {
                    if let Some(strokes) = doc.segment_marker_strokes(o.id) {
                        for [start, end] in strokes {
                            mesh.styled_path(
                                &[vp.screen(start), vp.screen(end)],
                                false,
                                stroke,
                                col,
                            );
                        }
                    }
                }
                ref kind if kind.is_filled_region() => {
                    let polygon_object = polygon_fills.next().unwrap();
                    if let Some(points) = doc.filled_region_points(polygon_object.id) {
                        screen.clear();
                        screen.extend(points.into_iter().map(|point| vp.screen(point)));
                        let fill = match doc.effective_visual_style(polygon_object.id) {
                            Some(VisualStyle::Polygon { color, opacity }) => {
                                rgba(color, f32::from(opacity) / 65535.)
                            }
                            _ => [0.96, 0.58, 0.22, 0.5],
                        };
                        mesh.polygon(screen, fill);
                    }
                }
                _ => {}
            }
        }
        for o in doc.objects().iter().filter(|o| doc.is_displayed(o.id)) {
            if let Some(p) = doc.position(o.id) {
                let (radius, color) = match doc.effective_visual_style(o.id) {
                    Some(VisualStyle::Point { shape, color }) => {
                        (point_radius(shape), rgba(color, 1.))
                    }
                    _ => (4., blue),
                };
                mesh.disk(
                    vp.screen(p),
                    if doc.selected.contains(&o.id) {
                        radius + 1.5
                    } else {
                        radius
                    },
                    if doc.selected.contains(&o.id) {
                        selected
                    } else {
                        color
                    },
                );
            }
            if let Some(images) = doc.point_iteration_images(o.id) {
                let (radius, color) = match doc.effective_visual_style(o.id) {
                    Some(VisualStyle::Point { shape, color }) => {
                        (point_radius(shape), rgba(color, 1.))
                    }
                    _ => (2., blue),
                };
                let highlighted = doc.selected.contains(&o.id)
                    || matches!(o.kind, Kind::IterationBinding(_, parent) if doc.selected.contains(&parent));
                for point in images {
                    mesh.disk(
                        vp.screen(point),
                        if highlighted { radius + 1.5 } else { radius },
                        if highlighted { selected } else { color },
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_cache_key_tracks_static_traces_and_bypasses_when_fading() {
        let vp = Viewport {
            rect: egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(800., 600.)),
            scale: 1.0,
            center: Point { x: 400., y: 300. },
        };
        let vp_key = ViewportCacheKey::from_frame(&vp, [800, 600], 1.0);
        let first = TraceSample::new(TraceMark::Point(
            Point { x: 10., y: 20. },
            RgbColor {
                red: 255,
                green: 0,
                blue: 0,
            },
        ));
        let traces = vec![first];
        let k1 = TraceCacheKey::from_traces(vp_key, &traces, None);
        let k2 = TraceCacheKey::from_traces(vp_key, &traces, None);
        assert!(k1.is_some());
        assert_eq!(k1, k2);
        // Fading traces must bypass static trace cache so alpha updates smoothly.
        assert!(TraceCacheKey::from_traces(vp_key, &traces, Some(2.0)).is_none());

        let mut more = traces;
        more.push(TraceSample::new(TraceMark::Point(
            Point { x: 30., y: 40. },
            RgbColor {
                red: 0,
                green: 0,
                blue: 255,
            },
        )));
        let k3 = TraceCacheKey::from_traces(vp_key, &more, None);
        assert_ne!(k1, k3);
    }
}

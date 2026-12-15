//! GPU geometry renderer (wgpu pipeline, indexed vertex/index buffer reuse, 4x MSAA).

use super::*;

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

struct Mesh {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    width: f32,
    height: f32,
    ppp: f32,
    is_srgb: bool,
}
impl Mesh {
    fn locus_strokes(
        &mut self,
        vp: &Viewport,
        samples: &[crate::document::LocusStroke],
        selection_color: Option<[f32; 4]>,
        alpha: f32,
    ) {
        for sample in samples {
            let VisualStyle::Stroke { line, color } = sample.style else {
                continue;
            };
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
    fn v(&self, p: Pos2, c: [f32; 4]) -> Vertex {
        let color = if self.is_srgb {
            [
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
                c[3],
            ]
        } else {
            c
        };
        Vertex {
            pos: [
                2. * p.x * self.ppp / self.width - 1.,
                1. - 2. * p.y * self.ppp / self.height,
            ],
            color,
        }
    }
    fn tri(&mut self, a: Pos2, b: Pos2, c: Pos2, col: [f32; 4]) {
        let base = self.vertices.len() as u32;
        self.vertices
            .extend_from_slice(&[self.v(a, col), self.v(b, col), self.v(c, col)]);
        self.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    fn line(&mut self, a: Pos2, b: Pos2, w: f32, col: [f32; 4]) {
        let d = b - a;
        let n = d.length();
        if n < 0.01 {
            return;
        }
        let off = egui::vec2(-d.y / n, d.x / n) * w / 2.;
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&[
            self.v(a + off, col),
            self.v(b + off, col),
            self.v(b - off, col),
            self.v(a - off, col),
        ]);
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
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
        if style.pattern == LinePattern::Solid {
            for pair in points.windows(2) {
                self.line(pair[0], pair[1], width, color);
            }
            if closed {
                self.line(points[points.len() - 1], points[0], width, color);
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
                    self.line(
                        a + delta * (along / length),
                        a + delta * ((along + step) / length),
                        width,
                        color,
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
    fn disk(&mut self, p: Pos2, r: f32, col: [f32; 4]) {
        const SEGMENTS: u32 = 20;
        let center_idx = self.vertices.len() as u32;
        self.vertices.push(self.v(p, col));
        for i in 0..SEGMENTS {
            let a = i as f32 * std::f32::consts::TAU / SEGMENTS as f32;
            self.vertices
                .push(self.v(p + egui::vec2(a.cos(), a.sin()) * r, col));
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
        let base = self.vertices.len() as u32;
        for &point in points {
            let vertex = self.v(point, fill);
            self.vertices.push(vertex);
        }
        for [a, b, c] in triangles {
            self.indices
                .extend_from_slice(&[base + a as u32, base + b as u32, base + c as u32]);
        }
    }
}

#[derive(PartialEq, Eq)]
struct MeshCacheKey {
    vp_rect: [u32; 4],
    vp_scale: u32,
    vp_center: [u64; 2],
    size: [u32; 2],
    ppp: u32,
    selection_color: [u8; 3],
}

pub struct GeometryRenderer {
    pipeline: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    sample_count: u32,
    msaa_target: Option<(wgpu::TextureView, [u32; 2])>,
    vertex_buffer: Option<(wgpu::Buffer, usize)>,
    index_buffer: Option<(wgpu::Buffer, usize)>,
    cached_doc: Option<std::sync::Arc<crate::document::EvaluatedDocument>>,
    cached_key: Option<MeshCacheKey>,
    cached_index_count: u32,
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
            vertex_buffer: None,
            index_buffer: None,
            cached_doc: None,
            cached_key: None,
            cached_index_count: 0,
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
        let cache_key = MeshCacheKey {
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
            selection_color: preferences.selection_color,
        };
        let cache_hit = traces.is_empty()
            && self
                .cached_doc
                .as_ref()
                .is_some_and(|cached| std::sync::Arc::ptr_eq(cached, doc))
            && self.cached_key.as_ref() == Some(&cache_key);
        if !cache_hit {
            doc.prepare_locus_strokes(384);
            let mut mesh = Mesh {
                vertices: Vec::new(),
                indices: Vec::new(),
                width: size[0] as f32,
                height: size[1] as f32,
                ppp,
                is_srgb: self.format.is_srgb(),
            };
            Self::build_mesh(&mut mesh, doc, vp, traces, &preferences);
            self.cached_index_count = mesh.indices.len() as u32;
            if !mesh.vertices.is_empty() && !mesh.indices.is_empty() {
                let vertex_bytes: &[u8] = bytemuck::cast_slice(&mesh.vertices);
                let index_bytes: &[u8] = bytemuck::cast_slice(&mesh.indices);
                let needs_vbuf = self
                    .vertex_buffer
                    .as_ref()
                    .is_none_or(|(_, cap)| *cap < vertex_bytes.len());
                if needs_vbuf {
                    let cap = vertex_bytes.len().next_power_of_two().max(4096);
                    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("sketch vertices"),
                        size: cap as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    self.vertex_buffer = Some((buffer, cap));
                }
                if let Some((buffer, _)) = &self.vertex_buffer {
                    queue.write_buffer(buffer, 0, vertex_bytes);
                }
                let needs_ibuf = self
                    .index_buffer
                    .as_ref()
                    .is_none_or(|(_, cap)| *cap < index_bytes.len());
                if needs_ibuf {
                    let cap = index_bytes.len().next_power_of_two().max(4096);
                    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("sketch indices"),
                        size: cap as u64,
                        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    self.index_buffer = Some((buffer, cap));
                }
                if let Some((buffer, _)) = &self.index_buffer {
                    queue.write_buffer(buffer, 0, index_bytes);
                }
            }
            if traces.is_empty() {
                self.cached_doc = Some(std::sync::Arc::clone(doc));
                self.cached_key = Some(cache_key);
            } else {
                self.cached_doc = None;
                self.cached_key = None;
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
        if self.cached_index_count > 0
            && let (Some((vbuf, _)), Some((ibuf, _))) = (&self.vertex_buffer, &self.index_buffer)
        {
            let x = (vp.rect.min.x * ppp).max(0.) as u32;
            let y = (vp.rect.min.y * ppp).max(0.) as u32;
            let right = (vp.rect.max.x * ppp).min(size[0] as f32) as u32;
            let bottom = (vp.rect.max.y * ppp).min(size[1] as f32) as u32;
            if right > x && bottom > y {
                pass.set_scissor_rect(x, y, right - x, bottom - y);
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, vbuf.slice(..));
                pass.set_index_buffer(ibuf.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.cached_index_count, 0, 0..1);
            }
        }
    }

    fn build_mesh(
        mesh: &mut Mesh,
        doc: &crate::document::EvaluatedDocument,
        vp: &Viewport,
        traces: &[TraceSample],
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
        let trace_now = std::time::Instant::now();
        for sample in traces {
            let alpha = preferences.trace_fade_seconds.map_or(1., |seconds| {
                (1. - trace_now.duration_since(sample.created_at).as_secs_f32() / seconds)
                    .clamp(0., 1.)
            });
            if alpha <= 0. {
                continue;
            }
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
                    let center = vp.screen(*center);
                    let radius = (*radius as f32 * vp.scale).abs();
                    let points = (0..64)
                        .map(|step| {
                            let angle = step as f32 * std::f32::consts::TAU / 64.;
                            center + egui::vec2(angle.cos(), angle.sin()) * radius
                        })
                        .collect::<Vec<_>>();
                    mesh.styled_path(
                        &points,
                        true,
                        SegmentLineStyle {
                            width: LineWidth::Hairline,
                            pattern: LinePattern::Solid,
                        },
                        rgba(*color, alpha),
                    );
                }
                TraceMark::Arc(points, color) => {
                    let screen = points
                        .iter()
                        .copied()
                        .map(|point| vp.screen(point))
                        .collect::<Vec<_>>();
                    mesh.styled_path(
                        &screen,
                        false,
                        SegmentLineStyle {
                            width: LineWidth::Hairline,
                            pattern: LinePattern::Solid,
                        },
                        rgba(*color, alpha),
                    );
                }
                TraceMark::Polygon(points, color) => {
                    let screen = points
                        .iter()
                        .copied()
                        .map(|point| vp.screen(point))
                        .collect::<Vec<_>>();
                    mesh.polygon(&screen, rgba(*color, 0.025 * alpha));
                }
            }
        }
        // Draw paths first and points last.
        let mut polygon_fills = ordered_region_fills(doc).into_iter();
        for o in doc.objects() {
            if !doc.is_displayed(o.id) {
                continue;
            }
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
                    let screen = points.into_iter().map(|p| vp.screen(p)).collect::<Vec<_>>();
                    mesh.polygon(
                        &screen,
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
                    let screen = points.into_iter().map(|p| vp.screen(p)).collect::<Vec<_>>();
                    mesh.polygon(
                        &screen,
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
                    let c = vp.screen(center);
                    let r = (radius as f32 * vp.scale).abs();
                    if r > 0.5 && r < 100000. {
                        let n = ((r * 0.45) as usize).clamp(32, 256);
                        let points = (0..n)
                            .map(|i| {
                                let t = i as f32 * std::f32::consts::TAU / n as f32;
                                c + egui::vec2(t.cos(), t.sin()) * r
                            })
                            .collect::<Vec<_>>();
                        mesh.styled_path(&points, true, stroke, col);
                    }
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
                    let points = points.into_iter().map(|p| vp.screen(p)).collect::<Vec<_>>();
                    mesh.styled_path(&points, false, stroke, col);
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
                    let screen = surface
                        .points
                        .into_iter()
                        .map(|point| vp.screen(point))
                        .collect::<Vec<_>>();
                    mesh.polygon(&screen, fill);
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
                        let c = vp.screen(a);
                        let r = (radius as f32 * vp.scale).abs();
                        if r > 0.5 && r < 100000. {
                            let n = ((r * 0.45) as usize).clamp(32, 256);
                            let points = (0..n)
                                .map(|i| {
                                    let t = i as f32 * std::f32::consts::TAU / n as f32;
                                    c + egui::vec2(t.cos(), t.sin()) * r
                                })
                                .collect::<Vec<_>>();
                            mesh.styled_path(&points, true, stroke, col);
                        }
                    }
                }
                ref kind if kind.is_arc() => {
                    if let Some(points) = doc.arc_points(o.id, 128) {
                        let screen = points
                            .into_iter()
                            .map(|point| vp.screen(point))
                            .collect::<Vec<_>>();
                        mesh.styled_path(&screen, false, stroke, col);
                    }
                }
                Kind::AngleMarker(..)
                | Kind::SignedAngleValue(..)
                | Kind::PolarAngleValue(..)
                | Kind::VertexAngleValue(..) => {
                    if let Some(marker) = doc.angle_marker_geometry(o.id) {
                        let screen = marker
                            .sector
                            .into_iter()
                            .map(|point| vp.screen(point))
                            .collect::<Vec<_>>();
                        mesh.polygon(
                            &screen,
                            [
                                col[0],
                                col[1],
                                col[2],
                                f32::from(o.angle_marker_style.unwrap().opacity) / 65535.,
                            ],
                        );
                        for path in marker.strokes {
                            let screen = path
                                .into_iter()
                                .map(|point| vp.screen(point))
                                .collect::<Vec<_>>();
                            mesh.styled_path(&screen, false, stroke, col);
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
                        let screen = points
                            .into_iter()
                            .map(|point| vp.screen(point))
                            .collect::<Vec<_>>();
                        let fill = match doc.effective_visual_style(polygon_object.id) {
                            Some(VisualStyle::Polygon { color, opacity }) => {
                                rgba(color, f32::from(opacity) / 65535.)
                            }
                            _ => [0.96, 0.58, 0.22, 0.5],
                        };
                        mesh.polygon(&screen, fill);
                    }
                }
                _ => {}
            }
        }
        for o in doc.objects() {
            if !doc.is_displayed(o.id) {
                continue;
            }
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

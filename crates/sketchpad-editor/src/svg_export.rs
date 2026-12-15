//! SVG and interactive HTML5 page export.

use super::*;

fn css_color(color: RgbColor) -> String {
    format!("#{:02x}{:02x}{:02x}", color.red, color.green, color.blue)
}
fn svg_stroke(style: Option<VisualStyle>) -> String {
    if let Some(VisualStyle::Stroke { line, color }) = style {
        let dash = match line.pattern {
            LinePattern::Solid => String::new(),
            LinePattern::Dashed => " stroke-dasharray=\"9 6\"".into(),
            LinePattern::Dotted => " stroke-dasharray=\"2 5\"".into(),
        };
        format!(
            " stroke=\"{}\" stroke-width=\"{}\"{}",
            css_color(color),
            line_width(line.width),
            dash
        )
    } else {
        String::new()
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = ((chunk[0] as u32) << 16)
            | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8)
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub(super) fn xml_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn svg_page(doc: &Document, vp: &Viewport) -> Result<String, String> {
    svg_page_with_button_offset(doc, vp, egui::Vec2::ZERO)
}

pub fn svg_page_with_button_offset(
    doc: &Document,
    vp: &Viewport,
    button_offset: egui::Vec2,
) -> Result<String, String> {
    svg_page_with_layout(doc, vp, button_offset, vp.rect, None)
}

pub fn svg_page_on_paper(
    doc: &Document,
    vp: &Viewport,
    button_offset: egui::Vec2,
    paper_width_mm: f32,
    paper_height_mm: f32,
) -> Result<String, String> {
    const PX_PER_MM: f32 = 96. / 25.4;
    let paper = Rect::from_min_size(
        Pos2::ZERO,
        egui::vec2(paper_width_mm * PX_PER_MM, paper_height_mm * PX_PER_MM),
    );
    svg_page_with_layout(
        doc,
        vp,
        button_offset,
        paper,
        Some((paper_width_mm, paper_height_mm)),
    )
}

#[derive(Clone, Copy)]
enum SvgInterior {
    Picture(usize),
    Region(usize),
}

fn ordered_svg_interiors(doc: &Document) -> Vec<SvgInterior> {
    let mut interiors = ordered_picture_ids(doc)
        .into_iter()
        .map(SvgInterior::Picture)
        .chain(
            doc.objects()
                .iter()
                .filter(|object| doc.is_displayed(object.id) && object.kind.is_filled_region())
                .map(|object| SvgInterior::Region(object.id)),
        )
        .collect::<Vec<_>>();
    let rank = |interior: SvgInterior| match interior {
        SvgInterior::Picture(id) => doc.picture_order(id),
        SvgInterior::Region(id) => doc.objects()[id - 1].interior_order,
    };
    let fallback = |interior: SvgInterior| match interior {
        SvgInterior::Picture(id) => (0, id),
        SvgInterior::Region(id) => (1, id),
    };
    interiors.sort_by(|first, second| match (rank(*first), rank(*second)) {
        (Some(first_rank), Some(second_rank)) => first_rank
            .cmp(&second_rank)
            .then_with(|| fallback(*first).cmp(&fallback(*second))),
        _ => fallback(*first).cmp(&fallback(*second)),
    });
    interiors
}

fn write_svg_picture(
    svg: &mut String,
    doc: &Document,
    vp: &Viewport,
    id: usize,
) -> Result<(), String> {
    if let Some(mesh) = doc.sampled_image_mesh(id, 900) {
        let (width, height) = crate::image_records::ImageFile::png_size(mesh.png)?;
        writeln!(
            svg,
            "<defs><image id=\"sampled-picture-{id}\" width=\"{width}\" height=\"{height}\" href=\"data:image/png;base64,{}\"/></defs>",
            base64(mesh.png)
        )
        .unwrap();
        for (index, triangle) in mesh.triangles.into_iter().enumerate() {
            let [(first, first_uv), (second, second_uv), (third, third_uv)] =
                triangle.map(|vertex| mesh.vertices[vertex as usize]);
            let source = [
                (
                    f64::from(first_uv[0]) * f64::from(width),
                    f64::from(first_uv[1]) * f64::from(height),
                ),
                (
                    f64::from(second_uv[0]) * f64::from(width),
                    f64::from(second_uv[1]) * f64::from(height),
                ),
                (
                    f64::from(third_uv[0]) * f64::from(width),
                    f64::from(third_uv[1]) * f64::from(height),
                ),
            ];
            let destination = [vp.screen(first), vp.screen(second), vp.screen(third)];
            let source_u = (source[1].0 - source[0].0, source[1].1 - source[0].1);
            let source_v = (source[2].0 - source[0].0, source[2].1 - source[0].1);
            let determinant = source_u.0 * source_v.1 - source_u.1 * source_v.0;
            if determinant.abs() <= f64::EPSILON {
                continue;
            }
            let destination_u = destination[1] - destination[0];
            let destination_v = destination[2] - destination[0];
            let a = (f64::from(destination_u.x) * source_v.1
                - f64::from(destination_v.x) * source_u.1)
                / determinant;
            let c = (-f64::from(destination_u.x) * source_v.0
                + f64::from(destination_v.x) * source_u.0)
                / determinant;
            let b = (f64::from(destination_u.y) * source_v.1
                - f64::from(destination_v.y) * source_u.1)
                / determinant;
            let d = (-f64::from(destination_u.y) * source_v.0
                + f64::from(destination_v.y) * source_u.0)
                / determinant;
            let e = f64::from(destination[0].x) - a * source[0].0 - c * source[0].1;
            let f = f64::from(destination[0].y) - b * source[0].0 - d * source[0].1;
            let points = destination
                .map(|point| format!("{},{}", point.x, point.y))
                .join(" ");
            writeln!(
                svg,
                "<clipPath id=\"sampled-picture-{id}-{index}\" clipPathUnits=\"userSpaceOnUse\"><polygon points=\"{points}\"/></clipPath><g clip-path=\"url(#sampled-picture-{id}-{index})\"><use href=\"#sampled-picture-{id}\" transform=\"matrix({a} {b} {c} {d} {e} {f})\"/></g>"
            )
            .unwrap();
        }
    } else if let Some((_, png, transform, polygon)) = doc.cropped_image(id) {
        let (width, height) = crate::image_records::ImageFile::png_size(png)?;
        let origin = vp.screen(Point {
            x: transform[2],
            y: transform[5],
        });
        let points = polygon
            .into_iter()
            .map(|point| {
                let point = vp.screen(point);
                format!("{},{}", point.x, point.y)
            })
            .collect::<Vec<_>>()
            .join(" ");
        writeln!(
            svg,
            "<clipPath id=\"picture-crop-{id}\" clipPathUnits=\"userSpaceOnUse\"><polygon points=\"{points}\"/></clipPath>"
        )
        .unwrap();
        writeln!(svg,
            "<g clip-path=\"url(#picture-crop-{id})\"><image width=\"{width}\" height=\"{height}\" transform=\"matrix({} {} {} {} {} {})\" href=\"data:image/png;base64,{}\"/></g>",
            transform[0] * vp.scale as f64, transform[3] * vp.scale as f64,
            transform[1] * vp.scale as f64, transform[4] * vp.scale as f64,
            origin.x, origin.y, base64(png)).unwrap();
    } else if let Some((_, png, transforms)) = doc.image_instances(id) {
        let (width, height) = crate::image_records::ImageFile::png_size(png)?;
        for transform in transforms {
            let origin = vp.screen(Point {
                x: transform[2],
                y: transform[5],
            });
            writeln!(svg,
                "<image width=\"{width}\" height=\"{height}\" transform=\"matrix({} {} {} {} {} {})\" href=\"data:image/png;base64,{}\"/>",
                transform[0] * vp.scale as f64, transform[3] * vp.scale as f64,
                transform[1] * vp.scale as f64, transform[4] * vp.scale as f64,
                origin.x, origin.y, base64(png)).unwrap();
        }
    }
    Ok(())
}

fn write_svg_region(svg: &mut String, doc: &Document, vp: &Viewport, id: usize) {
    let Some(points) = doc.filled_region_points(id) else {
        return;
    };
    let vertices = points
        .into_iter()
        .map(|point| {
            let at = vp.screen(point);
            format!("{},{}", at.x, at.y)
        })
        .collect::<Vec<_>>()
        .join(" ");
    writeln!(
        svg,
        "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"none\"/>",
        vertices,
        match doc.effective_visual_style(id) {
            Some(VisualStyle::Polygon { color, .. }) => css_color(color),
            _ => "#f6ad60".into(),
        },
        match doc.effective_visual_style(id) {
            Some(VisualStyle::Polygon { opacity, .. }) => f64::from(opacity) / 65535.,
            _ => 0.5,
        }
    )
    .unwrap();
}

fn svg_page_with_layout(
    doc: &Document,
    vp: &Viewport,
    button_offset: egui::Vec2,
    page: Rect,
    physical_size_mm: Option<(f32, f32)>,
) -> Result<String, String> {
    let evaluated = doc.evaluated();
    let doc = &*evaluated;
    if doc.partial_view
        && doc.objects().iter().any(|object| {
            object.page == doc.active_page
                && !object.deleted
                && matches!(object.kind, Kind::Unsupported(_))
        })
    {
        return Err("This document contains objects that cannot be exported yet".into());
    }
    let r = vp.rect;
    if !r.is_finite()
        || r.width() <= 0.
        || r.height() <= 0.
        || !page.is_finite()
        || page.width() <= 0.
        || page.height() <= 0.
    {
        return Err("No visible sketch viewport".into());
    }
    let (width, height) = physical_size_mm.map_or_else(
        || (r.width().to_string(), r.height().to_string()),
        |(width, height)| (format!("{width}mm"), format!("{height}mm")),
    );
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\">\n<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"white\"/>\n<defs><clipPath id=\"sketch-clip\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath></defs>\n<g clip-path=\"url(#sketch-clip)\">\n",
        width,
        height,
        page.min.x,
        page.min.y,
        page.width(),
        page.height(),
        page.min.x,
        page.min.y,
        page.width(),
        page.height(),
        r.min.x,
        r.min.y,
        r.width(),
        r.height(),
    );
    for interior in ordered_svg_interiors(doc) {
        match interior {
            SvgInterior::Picture(id) => write_svg_picture(&mut svg, doc, vp, id)?,
            SvgInterior::Region(id) => write_svg_region(&mut svg, doc, vp, id),
        }
    }
    svg.push_str("<g fill=\"none\" stroke=\"#d4dbe1\" stroke-width=\"1\">\n");
    let mut grid = grid_geometry(doc, vp);
    grid.dots.append(&mut grid.selected_dots);
    grid.lines.append(&mut grid.selected_lines);
    grid.polar_paths.append(&mut grid.selected_polar_paths);
    for point in grid.dots {
        writeln!(
            svg,
            "<circle cx=\"{}\" cy=\"{}\" r=\"1.2\" fill=\"#d4dbe1\" stroke=\"none\"/>",
            point.x, point.y
        )
        .unwrap();
    }
    for (a, b) in grid.lines {
        writeln!(
            svg,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
            a.x, a.y, b.x, b.y
        )
        .unwrap();
    }
    for path in grid.polar_paths {
        let points = path
            .iter()
            .map(|point| format!("{},{}", point.x, point.y))
            .collect::<Vec<_>>()
            .join(" ");
        writeln!(svg, "<polyline points=\"{points}\"/>").unwrap();
    }
    svg.push_str("</g>\n<g fill=\"none\" stroke=\"#24303d\" stroke-width=\"2\">\n");
    for (a, b, _) in defined_axis_annotations(doc, vp).0 {
        writeln!(
            svg,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke-width=\"1\"/>",
            a.x, a.y, b.x, b.y
        )
        .unwrap();
    }
    for o in doc.objects().iter().filter(|o| doc.is_displayed(o.id)) {
        if let Some((a, b, mode)) = doc.line_points(o.id)
            && let Some((a, b)) = clipped_line(vp.screen(a), vp.screen(b), mode, r)
        {
            writeln!(
                svg,
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{}/>",
                a.x,
                a.y,
                b.x,
                b.y,
                svg_stroke(doc.effective_visual_style(o.id))
            )
            .unwrap();
        }
        if let Some(strokes) = doc
            .locus_styled_strokes(o.id, 384)
            .or_else(|| doc.mapped_collection_strokes(o.id, 384))
            .or_else(|| doc.sampled_mapped_styled_strokes(o.id, 384))
        {
            for sample in strokes {
                if let Some((a, b)) = clipped_line(
                    vp.screen(sample.start),
                    vp.screen(sample.end),
                    sample.mode,
                    r,
                ) {
                    writeln!(
                        svg,
                        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{}/>",
                        a.x,
                        a.y,
                        b.x,
                        b.y,
                        svg_stroke(Some(sample.style))
                    )
                    .unwrap();
                }
            }
        } else if let Some(surfaces) = doc
            .mapped_collection_surfaces(o.id, 384)
            .or_else(|| doc.locus_surfaces(o.id, 384))
        {
            for surface in surfaces {
                let vertices = surface
                    .points
                    .into_iter()
                    .map(|point| {
                        let at = vp.screen(point);
                        format!("{},{}", at.x, at.y)
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                writeln!(
                    svg,
                    "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"none\"/>",
                    vertices,
                    match surface.style {
                        VisualStyle::Polygon { color, .. } => css_color(color),
                        _ => unreachable!(),
                    },
                    match surface.style {
                        VisualStyle::Polygon { opacity, .. } => f64::from(opacity) / 65535.,
                        _ => unreachable!(),
                    }
                )
                .unwrap();
            }
        } else if let Some(points) = doc.plot_sample_points(o.id, 384) {
            if let Some(VisualStyle::Stroke { line, color }) = doc.effective_visual_style(o.id) {
                let radius = line_width(line.width).max(1.5);
                for point in points {
                    let point = vp.screen(point);
                    writeln!(
                        svg,
                        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"none\"/>",
                        point.x,
                        point.y,
                        radius,
                        css_color(color)
                    )
                    .unwrap();
                }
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
                    let points = path
                        .iter()
                        .map(|p| format!("{},{}", p.x, p.y))
                        .collect::<Vec<_>>()
                        .join(" ");
                    writeln!(
                        svg,
                        "<polyline points=\"{}\"{}/>",
                        points,
                        svg_stroke(doc.effective_visual_style(o.id))
                    )
                    .unwrap();
                }
            } else {
                for &(start, end, mode) in &segments {
                    if let Some((a, b)) = clipped_line(vp.screen(start), vp.screen(end), mode, r) {
                        writeln!(
                            svg,
                            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#b43a9b\"/>",
                            a.x, a.y, b.x, b.y
                        )
                        .unwrap();
                    }
                }
            }
            for (tip, wing) in plot_arrow_segments(doc, vp, o.id, &segments) {
                writeln!(
                    svg,
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{}/>",
                    tip.x,
                    tip.y,
                    wing.x,
                    wing.y,
                    svg_stroke(doc.effective_visual_style(o.id))
                )
                .unwrap();
            }
        }
        if let Some((center, radius)) = doc.circle_points(o.id) {
            let at = vp.screen(center);
            writeln!(
                svg,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\"{}/>",
                at.x,
                at.y,
                radius as f32 * vp.scale,
                svg_stroke(doc.effective_visual_style(o.id))
            )
            .unwrap();
        }
        if let Some(points) = doc.arc_points(o.id, 128) {
            let mut points = points.into_iter();
            if let Some(first) = points.next() {
                let at = vp.screen(first);
                write!(
                    svg,
                    "<path{} d=\"M {} {}",
                    svg_stroke(doc.effective_visual_style(o.id)),
                    at.x,
                    at.y
                )
                .unwrap();
                for p in points {
                    let at = vp.screen(p);
                    write!(svg, " L {} {}", at.x, at.y).unwrap();
                }
                svg.push_str("\"/>\n");
            }
        }
        if let Some(marker) = doc.angle_marker_geometry(o.id) {
            let style = doc.effective_visual_style(o.id);
            let color = match style {
                Some(VisualStyle::Stroke { color, .. }) => css_color(color),
                _ => "#404040".into(),
            };
            let vertices = |points: &[Point]| {
                points
                    .iter()
                    .map(|point| {
                        let at = vp.screen(*point);
                        format!("{},{}", at.x, at.y)
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            writeln!(
                svg,
                "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"none\"/>",
                vertices(&marker.sector),
                color,
                f64::from(o.angle_marker_style.unwrap().opacity) / 65535.
            )
            .unwrap();
            for path in marker.strokes {
                writeln!(
                    svg,
                    "<polyline points=\"{}\" fill=\"none\"{}/>",
                    vertices(&path),
                    svg_stroke(style)
                )
                .unwrap();
            }
            for arrow in marker.arrows {
                writeln!(
                    svg,
                    "<polygon points=\"{}\" fill=\"{}\" stroke=\"none\"/>",
                    vertices(&arrow),
                    color
                )
                .unwrap();
            }
        }
        if let Some(strokes) = doc.segment_marker_strokes(o.id) {
            for [start, end] in strokes {
                let start = vp.screen(start);
                let end = vp.screen(end);
                writeln!(
                    svg,
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{}/>",
                    start.x,
                    start.y,
                    end.x,
                    end.y,
                    svg_stroke(doc.effective_visual_style(o.id))
                )
                .unwrap();
            }
        }
        if let Some(polygons) = doc.colorized_polygon_iteration_images(o.id) {
            let opacity = match doc.effective_visual_style(o.id) {
                Some(VisualStyle::Polygon { opacity, .. }) => opacity,
                _ => 32767,
            };
            for (points, color) in polygons {
                let vertices = points
                    .into_iter()
                    .map(|point| {
                        let at = vp.screen(point);
                        format!("{},{}", at.x, at.y)
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                writeln!(
                    svg,
                    "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"none\"/>",
                    vertices,
                    css_color(color),
                    f64::from(opacity) / 65535.
                )
                .unwrap();
            }
        } else if let Some(polygons) = doc.polygon_iteration_images(o.id) {
            let (color, opacity) = match doc.effective_visual_style(o.id) {
                Some(VisualStyle::Polygon { color, opacity }) => (css_color(color), opacity),
                _ => ("#f6ad60".into(), 32767),
            };
            for (points, paths) in polygons {
                let vertices = points
                    .into_iter()
                    .map(|p| {
                        let at = vp.screen(p);
                        format!("{},{}", at.x, at.y)
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                writeln!(
                    svg,
                    "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"none\"/>",
                    vertices,
                    color,
                    repeated_polygon_opacity(opacity, paths)
                )
                .unwrap();
            }
        }
        if let Some(disks) = doc.colorized_disk_iteration_images(o.id) {
            let opacity = match doc.effective_visual_style(o.id) {
                Some(VisualStyle::Polygon { opacity, .. }) => opacity,
                _ => 32767,
            };
            for (center, radius, color) in disks {
                let at = vp.screen(center);
                writeln!(svg,
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"none\"/>",
                    at.x, at.y, radius as f32 * vp.scale, css_color(color), f64::from(opacity) / 65535.
                ).unwrap();
            }
        }
        if let Some(segments) = doc.branch_segment_iteration_images(o.id) {
            for (a, b) in segments {
                let (a, b) = (vp.screen(a), vp.screen(b));
                writeln!(
                    svg,
                    "<line{} x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                    svg_stroke(doc.effective_visual_style(o.id)),
                    a.x,
                    a.y,
                    b.x,
                    b.y
                )
                .unwrap();
            }
        }
        if let Some(circles) = doc.circle_iteration_images(o.id) {
            for (center, radius) in circles {
                let center = vp.screen(center);
                writeln!(
                    svg,
                    "<circle{} cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\"/>",
                    svg_stroke(doc.effective_visual_style(o.id)),
                    center.x,
                    center.y,
                    (radius as f32 * vp.scale).abs()
                )
                .unwrap();
            }
        }
        if let Some(segments) = doc.segment_iteration_images(o.id) {
            for (start, end) in segments {
                let start = vp.screen(start);
                let end = vp.screen(end);
                writeln!(svg, "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#176bd6\" stroke-width=\"2\"/>", start.x, start.y, end.x, end.y).unwrap();
            }
        }
        if let Some(lines) = doc.line_iteration_images(o.id) {
            for (start, end) in lines {
                if let Some((a, b)) =
                    clipped_line(vp.screen(start), vp.screen(end), LineMode::Line, r)
                {
                    writeln!(
                        svg,
                        "<line{} x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                        svg_stroke(doc.effective_visual_style(o.id)),
                        a.x,
                        a.y,
                        b.x,
                        b.y
                    )
                    .unwrap();
                }
            }
        }
        if let Some(arcs) = doc.arc_iteration_images(o.id, 96) {
            for points in arcs {
                let vertices = points
                    .into_iter()
                    .map(|p| {
                        let at = vp.screen(p);
                        format!("{},{}", at.x, at.y)
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                writeln!(
                    svg,
                    "<polyline{} points=\"{}\" fill=\"none\"/>",
                    svg_stroke(doc.effective_visual_style(o.id)),
                    vertices
                )
                .unwrap();
            }
        }
        if let Some(rays) = doc.ray_iteration_images(o.id) {
            for (start, through) in rays {
                if let Some((a, b)) =
                    clipped_line(vp.screen(start), vp.screen(through), LineMode::Ray, r)
                {
                    writeln!(
                        svg,
                        "<line{} x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
                        svg_stroke(doc.effective_visual_style(o.id)),
                        a.x,
                        a.y,
                        b.x,
                        b.y
                    )
                    .unwrap();
                }
            }
        }
    }
    svg.push_str("</g>\n<g fill=\"#176bd6\">\n");
    for o in doc.objects().iter().filter(|o| doc.is_displayed(o.id)) {
        if let Some(p) = doc.position(o.id) {
            let at = vp.screen(p);
            let (radius, color) = match doc.effective_visual_style(o.id) {
                Some(VisualStyle::Point { shape, color }) => {
                    (point_radius(shape), css_color(color))
                }
                _ => (4., "#176bd6".into()),
            };
            writeln!(
                svg,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>",
                at.x, at.y, radius, color
            )
            .unwrap();
        }
    }
    for object in doc
        .objects()
        .iter()
        .filter(|object| doc.is_displayed(object.id))
    {
        if let Some(images) = doc.point_iteration_images(object.id) {
            let (radius, color) = match doc.effective_visual_style(object.id) {
                Some(VisualStyle::Point { shape, color }) => {
                    (point_radius(shape), css_color(color))
                }
                _ => (2., "#176bd6".into()),
            };
            for point in images {
                let at = vp.screen(point);
                writeln!(
                    svg,
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>",
                    at.x, at.y, radius, color
                )
                .unwrap();
            }
        }
    }
    svg.push_str("</g>\n<g fill=\"#232323\" font-family=\"sans-serif\" font-size=\"16\">\n");
    let mut math_fonts = None;
    let mapped_numeric_labels = doc.visible_mapped_numeric_label_images();
    for object in doc.objects().iter().filter(|o| doc.is_displayed(o.id)) {
        if let Some((text, rect)) = doc.text_content(object.id) {
            let at = vp.screen(Point {
                x: rect.left.into(),
                y: rect.top.into(),
            });
            let style = doc.text_font_state(object.id);
            let size = style.as_ref().map_or(16, |style| style.size_code);
            let family = style
                .as_ref()
                .map_or("sans-serif", |style| style.family.as_str())
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;");
            let weight = if style.as_ref().is_some_and(|style| style.bold) {
                "bold"
            } else {
                "normal"
            };
            let italic = if style.as_ref().is_some_and(|style| style.italic) {
                "italic"
            } else {
                "normal"
            };
            let decoration = if style.as_ref().is_some_and(|style| style.underline) {
                "underline"
            } else {
                "none"
            };
            let runs = doc.text_rich_runs(object.id);
            let families = doc.text_font_families().unwrap_or_default();
            let has_mixed_runs = runs.as_ref().is_some_and(|rows| {
                rows.iter()
                    .flatten()
                    .any(|run| run.style != crate::text_object::RichRunStyle::default())
            });
            let math = doc.text_math_nodes(object.id).and_then(|_| {
                let ctx =
                    math_fonts.get_or_insert_with(|| crate::render::math_text::font_context(doc));
                crate::render::math_text::measured_layout(doc, object.id, ctx)
            });
            if let Some(layout) = math {
                layout.write_svg(&mut svg, at);
            } else if has_mixed_runs {
                let mut line_y = at.y;
                for row in runs.unwrap().iter() {
                    let line_size = row
                        .iter()
                        .map(|run| run.style.size_code.unwrap_or(size) as f32)
                        .fold(size as f32, f32::max);
                    write!(
                        svg,
                        "<text x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"{}\">",
                        at.x,
                        line_y + line_size * 0.85,
                        family,
                        size
                    )
                    .unwrap();
                    for run in row {
                        let run_family = run
                            .style
                            .family_index
                            .and_then(|index| families.get(usize::from(index)))
                            .map(|name| {
                                format!(
                                    " font-family=\"{}\"",
                                    name.replace('&', "&amp;")
                                        .replace('"', "&quot;")
                                        .replace('<', "&lt;")
                                )
                            })
                            .unwrap_or_default();
                        let bold = run
                            .style
                            .bold
                            .unwrap_or_else(|| style.as_ref().is_some_and(|style| style.bold));
                        let slanted = run
                            .style
                            .italic
                            .unwrap_or_else(|| style.as_ref().is_some_and(|style| style.italic));
                        let underlined = run
                            .style
                            .underline
                            .unwrap_or_else(|| style.as_ref().is_some_and(|style| style.underline));
                        let run_color = run
                            .style
                            .rgb_color()
                            .map(|[red, green, blue]| {
                                format!(" fill=\"#{red:02x}{green:02x}{blue:02x}\"")
                            })
                            .unwrap_or_default();
                        let (run_size, baseline_shift) = run
                            .style
                            .script_metrics(f32::from(run.style.size_code.unwrap_or(size)));
                        let script = if baseline_shift == 0. {
                            String::new()
                        } else {
                            format!(" baseline-shift=\"{baseline_shift}px\"")
                        };
                        write!(
                            svg,
                            "<tspan{}{}{} font-size=\"{}\" font-weight=\"{}\" font-style=\"{}\" text-decoration=\"{}\">{}</tspan>",
                            run_family,
                            run_color,
                            script,
                            run_size,
                            if bold { "bold" } else { "normal" },
                            if slanted { "italic" } else { "normal" },
                            if underlined { "underline" } else { "none" },
                            xml_text(&run.text)
                        )
                        .unwrap();
                    }
                    svg.push_str("</text>\n");
                    line_y += (line_size * 1.1).max(19.);
                }
            } else {
                for (line, content) in text.split('\n').enumerate() {
                    writeln!(
                    svg,
                    "<text x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" font-style=\"{}\" text-decoration=\"{}\">{}</text>",
                    at.x,
                    at.y + size as f32 * 0.85 + line as f32 * 19.,
                    family,
                    size,
                    weight,
                    italic,
                    decoration,
                    xml_text(content)
                )
                .unwrap();
                }
            }
        }
        if let Some(labels) = doc.point_parameter_iteration_labels(object.id) {
            for (point, text) in labels {
                let at = vp.screen(point);
                writeln!(svg,"<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" dominant-baseline=\"central\">{}</text>",at.x,at.y,xml_text(&text)).unwrap();
            }
        }
        if let Some(labels) = doc.point_math_labels(object.id) {
            let ctx = math_fonts.get_or_insert_with(|| math_text::font_context(doc));
            for (point, nodes) in labels {
                let layout = math_text::measured_nodes(doc, object.id, &nodes, ctx);
                let at = vp.screen(point) - egui::vec2(layout.width, layout.height()) * 0.5;
                layout.write_svg(&mut svg, at);
            }
        } else {
            for (point, text) in doc
                .point_numeric_label(object.id)
                .map(|label| vec![label])
                .or_else(|| mapped_numeric_labels.get(&object.id).cloned())
                .unwrap_or_default()
            {
                let at = vp.screen(point);
                let style = doc.numeric_label_font_state(object.id);
                let size = style.as_ref().map_or(16, |style| style.size_code);
                let family = style
                    .as_ref()
                    .map_or("sans-serif", |style| style.family.as_str())
                    .replace('&', "&amp;")
                    .replace('"', "&quot;")
                    .replace('<', "&lt;");
                writeln!(svg,"<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" dominant-baseline=\"central\" font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" font-style=\"{}\" text-decoration=\"{}\">{}</text>",
                at.x,at.y,family,size,
                if style.as_ref().is_some_and(|style| style.bold) { "bold" } else { "normal" },
                if style.as_ref().is_some_and(|style| style.italic) { "italic" } else { "normal" },
                if style.as_ref().is_some_and(|style| style.underline) { "underline" } else { "none" },
                xml_text(&text)).unwrap();
            }
        }
        if table_layout::is_table(doc, object.id) {
            let ctx = math_fonts.get_or_insert_with(|| math_text::font_context(doc));
            if let Some(table) = table_layout::layout(vp, doc, object.id, ctx) {
                table.write_svg(&mut svg, object.id);
            }
        } else if let Some((anchor, lines)) = number_lines_for_object(doc, object.id) {
            let at = vp.rect.min + egui::vec2(anchor.0 as f32, anchor.1 as f32);
            for (line, content) in lines.iter().enumerate() {
                writeln!(
                    svg,
                    "<text x=\"{}\" y=\"{}\" xml:space=\"preserve\">{}</text>",
                    at.x + 4.,
                    at.y + 18. + line as f32 * 21.,
                    xml_text(content)
                )
                .unwrap();
            }
        }
        if let Some(label) = &object.label
            && label.visible()
            && let Ok(name) = label.name_utf8()
            && let Some(point) = doc.object_label_anchor(object.id)
        {
            let at = vp.screen(point);
            let offset = label.offset();
            let name = display_label_name(name);
            let style = doc.text_font_state(object.id);
            let size = style.as_ref().map_or(13, |style| style.size_code);
            let family = style
                .as_ref()
                .map_or("sans-serif", |style| style.family.as_str())
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;");
            writeln!(
                svg,
                "<text x=\"{}\" y=\"{}\" text-anchor=\"{}\" font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" font-style=\"{}\" text-decoration=\"{}\">{}</text>",
                at.x + offset.0 as f32,
                at.y + offset.1 as f32 + size as f32 * 0.85,
                if object.angle_marker_style.is_some() { "middle" } else { "start" },
                family,
                size,
                if style.as_ref().is_some_and(|style| style.bold) { "bold" } else { "normal" },
                if style.as_ref().is_some_and(|style| style.italic) { "italic" } else { "normal" },
                if style.as_ref().is_some_and(|style| style.underline) { "underline" } else { "none" },
                xml_text(name.as_ref())
            )
            .unwrap();
        }
    }
    let mut row = 0;
    for object in doc
        .objects()
        .iter()
        .filter(|object| doc.is_displayed(object.id))
    {
        let caption = doc
            .measurement_text(object.id)
            .or_else(|| doc.coordinate_measure_text(object.id))
            .or_else(|| doc.value_equation_text(object.id));
        if let Some(text) = caption {
            let style = doc.text_font_state(object.id);
            let size = style.as_ref().map_or(16, |style| style.size_code);
            let (x, y) = object
                .measurement_anchor
                .map(|(x, y)| {
                    (
                        r.min.x + x as f32 + 2.,
                        r.min.y + y as f32 + 7. + size as f32 * 0.85,
                    )
                })
                .unwrap_or((
                    r.min.x + 12.,
                    r.min.y + 12. + row as f32 * 20. + size as f32 * 0.85,
                ));
            writeln!(svg, "<text x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" font-style=\"{}\" text-decoration=\"{}\">{}</text>",
                x, y, xml_text(style.as_ref().map_or("sans-serif", |style| &style.family)).replace('"', "&quot;"), size,
                if style.as_ref().is_some_and(|style| style.bold) { "bold" } else { "normal" },
                if style.as_ref().is_some_and(|style| style.italic) { "italic" } else { "normal" },
                if style.as_ref().is_some_and(|style| style.underline) { "underline" } else { "none" }, xml_text(&text)).unwrap();
            row += 1;
        }
        if let Kind::FunctionDefinition(expression) | Kind::ReferencedFunction(_, expression) =
            &object.kind
        {
            let (x, y) = object
                .function_anchor
                .map(|(x, y)| (r.min.x + x as f32 + 2., r.min.y + y as f32 + 23.))
                .unwrap_or((r.min.x + 12., r.min.y + 28. + row as f32 * 20.));
            writeln!(
                svg,
                "<text x=\"{}\" y=\"{}\">{}</text>",
                x,
                y,
                xml_text(
                    &doc.function_display_text(object.id)
                        .unwrap_or_else(|| expression.display())
                )
            )
            .unwrap();
            row += 1;
        }
        if let Kind::DerivativeFunction(_, expression) = &object.kind {
            let (x, y) = object
                .function_anchor
                .map(|(x, y)| (r.min.x + x as f32 + 2., r.min.y + y as f32 + 23.))
                .unwrap_or((r.min.x + 12., r.min.y + 28. + row as f32 * 20.));
            writeln!(
                svg,
                "<text x=\"{}\" y=\"{}\">{}</text>",
                x,
                y,
                xml_text(
                    &doc.function_display_text(object.id)
                        .unwrap_or_else(|| { expression.display().replacen("f(x)", "f′(x)", 1) })
                )
            )
            .unwrap();
            row += 1;
        }
    }
    svg.push_str("</g>\n");
    for (label, anchor) in doc
        .objects()
        .iter()
        .filter(|object| doc.is_displayed(object.id))
        .filter_map(|object| object.kind.action_button_caption())
    {
        let box_rect = action_button_rect(vp, anchor, label).translate(button_offset);
        writeln!(svg, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" fill=\"#e7e9ed\" stroke=\"#5e6672\"/>", box_rect.min.x, box_rect.min.y, box_rect.width(), box_rect.height()).unwrap();
        writeln!(svg, "<text x=\"{}\" y=\"{}\" font-family=\"sans-serif\" font-size=\"14\" fill=\"#20242a\">{}</text>", box_rect.min.x + 5., box_rect.min.y + 15., xml_text(label)).unwrap();
    }
    for (at, label, vertical) in trigonometric_axis_labels(doc, vp) {
        writeln!(svg, "<text x=\"{}\" y=\"{}\" text-anchor=\"{}\" dominant-baseline=\"{}\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#24303d\">{label}</text>", at.x, at.y, if vertical { "end" } else { "middle" }, if vertical { "middle" } else { "hanging" }).unwrap();
    }
    for (at, label, vertical) in defined_axis_labels(doc, vp) {
        writeln!(svg, "<text x=\"{}\" y=\"{}\" text-anchor=\"{}\" dominant-baseline=\"{}\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#24303d\">{label}</text>", at.x, at.y, if vertical { "end" } else { "middle" }, if vertical { "middle" } else { "hanging" }).unwrap();
    }
    svg.push_str("</g>\n</svg>\n");
    Ok(svg)
}

pub fn append_svg_overlay(mut svg: String, overlay: &str) -> String {
    if overlay.is_empty() {
        return svg;
    }
    if let Some(pos) = svg.rfind("</g>\n</svg>") {
        svg.insert_str(pos, overlay);
    }
    svg
}

/// Wrap an exported page SVG in a self-contained interactive HTML5 viewer
/// with pan, wheel/button zoom, and fit-to-window reset.
pub fn html_page_from_svg(svg: &str, title: &str) -> String {
    let escaped_title = xml_text(title);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>{escaped_title}</title>
<style>
  html,body{{margin:0;height:100%;overflow:hidden;font-family:system-ui,-apple-system,sans-serif;background:#f3f4f6;color:#1f2937}}
  header{{display:flex;align-items:center;gap:8px;padding:6px 12px;background:#fff;border-bottom:1px solid #d1d5db;box-shadow:0 1px 2px rgba(0,0,0,.04)}}
  header h1{{margin:0 auto 0 0;font-size:14px;font-weight:600}}
  header button{{padding:3px 10px;border:1px solid #cbd5e1;border-radius:4px;background:#f8fafc;cursor:pointer;font-size:13px}}
  header button:hover{{background:#e2e8f0}}
  #zoom-label{{min-width:48px;text-align:right;font-size:12px;color:#475569}}
  #stage{{position:relative;width:100%;height:calc(100% - 39px);overflow:hidden;cursor:grab;display:flex;align-items:center;justify-content:center}}
  #stage.dragging{{cursor:grabbing}}
  #viewport{{transform-origin:center center;will-change:transform;box-shadow:0 2px 12px rgba(0,0,0,.08);background:#fff}}
  #viewport svg{{display:block}}
</style>
</head>
<body>
<header>
  <h1>{escaped_title}</h1>
  <button id="zoom-out" type="button" title="Zoom out">−</button>
  <span id="zoom-label">100%</span>
  <button id="zoom-in" type="button" title="Zoom in">+</button>
  <button id="zoom-reset" type="button">Reset</button>
</header>
<main id="stage"><div id="viewport">{svg}</div></main>
<script>
(()=>{{
  const stage=document.getElementById('stage'),vp=document.getElementById('viewport'),label=document.getElementById('zoom-label');
  let scale=1,tx=0,ty=0,drag=null;
  const render=()=>{{vp.style.transform=`translate(${{tx}}px,${{ty}}px) scale(${{scale}})`;label.textContent=`${{Math.round(scale*100)}}%`;}};
  const zoomBy=f=>{{scale=Math.min(12,Math.max(0.15,scale*f));render();}};
  document.getElementById('zoom-in').onclick=()=>zoomBy(1.2);
  document.getElementById('zoom-out').onclick=()=>zoomBy(1/1.2);
  document.getElementById('zoom-reset').onclick=()=>{{scale=1;tx=0;ty=0;render();}};
  stage.addEventListener('wheel',e=>{{e.preventDefault();zoomBy(e.deltaY<0?1.12:1/1.12);}},{{passive:false}});
  stage.addEventListener('pointerdown',e=>{{drag={{x:e.clientX-tx,y:e.clientY-ty}};stage.classList.add('dragging');stage.setPointerCapture(e.pointerId);}});
  stage.addEventListener('pointermove',e=>{{if(!drag)return;tx=e.clientX-drag.x;ty=e.clientY-drag.y;render();}});
  const stop=()=>{{drag=null;stage.classList.remove('dragging');}};
  stage.addEventListener('pointerup',stop);stage.addEventListener('pointercancel',stop);
}})();
</script>
</body>
</html>
"#
    )
}

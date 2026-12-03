use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Brush, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1StrokeStyle, D2D1_CAP_STYLE_ROUND,
    D2D1_ELLIPSE, D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
};

include!(concat!(env!("OUT_DIR"), "/generated_icons.rs"));

#[derive(Deserialize)]
pub struct IconMapConfig {
    pub fallback: String,
    pub types: HashMap<String, String>,
    pub plugins: HashMap<String, String>,
}

#[derive(Clone, Debug)]
pub enum SvgShape {
    Path(Vec<PathCmd>),
    Circle { cx: f32, cy: f32, r: f32 },
    Rect { x: f32, y: f32, w: f32, h: f32, rx: f32 },
    Line { x1: f32, y1: f32, x2: f32, y2: f32 },
    Polyline { pts: Vec<(f32, f32)>, closed: bool },
}

#[derive(Clone, Debug)]
pub enum PathCmd {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    CubicTo(f32, f32, f32, f32, f32, f32),
    Close,
}

pub struct SvgIconRegistry {
    map: IconMapConfig,
    parsed: HashMap<String, Vec<SvgShape>>,
}

static REGISTRY: OnceLock<SvgIconRegistry> = OnceLock::new();

pub fn svg_registry() -> &'static SvgIconRegistry {
    REGISTRY.get_or_init(|| {
        let map: IconMapConfig =
            serde_json::from_str(ICON_MAP_JSON).expect("valid icon_map.json");
        let mut parsed = HashMap::new();
        for (name, src) in EMBEDDED_SVGS {
            parsed.insert((*name).to_string(), parse_svg_shapes(src));
        }
        SvgIconRegistry { map, parsed }
    })
}

impl SvgIconRegistry {
    pub fn shapes_for_type(&self, icon_type: &str) -> &[SvgShape] {
        let file = self
            .map
            .types
            .get(icon_type)
            .map(String::as_str)
            .unwrap_or(&self.map.fallback);
        self.parsed
            .get(file)
            .or_else(|| self.parsed.get(&self.map.fallback))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn shapes_for_plugin(&self, plugin_id: &str, is_folder: bool) -> &[SvgShape] {
        if is_folder && plugin_id == "572be03c74c642baae319fc283e561a8" {
            return self.shapes_for_type("folder");
        }
        if plugin_id == "572be03c74c642baae319fc283e561a8" && !is_folder {
            return self.shapes_for_type("file");
        }
        if let Some(icon_type) = self.map.plugins.get(plugin_id) {
            return self.shapes_for_type(icon_type);
        }
        self.shapes_for_type("__fallback__")
    }

    pub fn map_config(&self) -> &IconMapConfig {
        &self.map
    }

    pub fn embedded_count(&self) -> usize {
        self.parsed.len()
    }
}

pub fn create_round_stroke_style(factory: &ID2D1Factory) -> Option<ID2D1StrokeStyle> {
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        ..Default::default()
    };
    unsafe { factory.CreateStrokeStyle(&props, None).ok() }
}

pub fn draw_svg_shapes(
    target: &ID2D1HwndRenderTarget,
    factory: &ID2D1Factory,
    stroke_style: Option<&ID2D1StrokeStyle>,
    shapes: &[SvgShape],
    rect: D2D_RECT_F,
    brush: &ID2D1Brush,
) {
    let w = (rect.right - rect.left).max(1.0);
    let h = (rect.bottom - rect.top).max(1.0);
    let scale = w.min(h) / 24.0;
    let ox = rect.left + (w - 24.0 * scale) / 2.0;
    let oy = rect.top + (h - 24.0 * scale) / 2.0;
    let sw = (2.0 * scale).max(1.0);

    let tx = |x: f32| ox + x * scale;
    let ty = |y: f32| oy + y * scale;

    unsafe {
        for shape in shapes {
            match shape {
                SvgShape::Line { x1, y1, x2, y2 } => {
                    target.DrawLine(
                        D2D_POINT_2F { x: tx(*x1), y: ty(*y1) },
                        D2D_POINT_2F { x: tx(*x2), y: ty(*y2) },
                        brush,
                        sw,
                        stroke_style,
                    );
                }
                SvgShape::Circle { cx, cy, r } => {
                    target.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: tx(*cx), y: ty(*cy) },
                            radiusX: *r * scale,
                            radiusY: *r * scale,
                        },
                        brush,
                        sw,
                        stroke_style,
                    );
                }
                SvgShape::Rect { x, y, w, h, rx } => {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: tx(*x),
                            top: ty(*y),
                            right: tx(*x + *w),
                            bottom: ty(*y + *h),
                        },
                        radiusX: *rx * scale,
                        radiusY: *rx * scale,
                    };
                    target.DrawRoundedRectangle(&rr, brush, sw, stroke_style);
                }
                SvgShape::Polyline { pts, closed } => {
                    if pts.len() < 2 {
                        continue;
                    }
                    if let Ok(geo) = factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            sink.BeginFigure(
                                D2D_POINT_2F { x: tx(pts[0].0), y: ty(pts[0].1) },
                                D2D1_FIGURE_BEGIN_HOLLOW,
                            );
                            for &(px, py) in &pts[1..] {
                                sink.AddLine(D2D_POINT_2F { x: tx(px), y: ty(py) });
                            }
                            sink.EndFigure(if *closed {
                                D2D1_FIGURE_END_CLOSED
                            } else {
                                D2D1_FIGURE_END_OPEN
                            });
                            let _ = sink.Close();
                            target.DrawGeometry(&geo, brush, sw, stroke_style);
                        }
                    }
                }
                SvgShape::Path(cmds) => {
                    if let Ok(geo) = factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            let mut figure_open = false;
                            for cmd in cmds {
                                match *cmd {
                                    PathCmd::MoveTo(x, y) => {
                                        if figure_open {
                                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                                        }
                                        sink.BeginFigure(
                                            D2D_POINT_2F { x: tx(x), y: ty(y) },
                                            D2D1_FIGURE_BEGIN_HOLLOW,
                                        );
                                        figure_open = true;
                                    }
                                    PathCmd::LineTo(x, y) => {
                                        if !figure_open {
                                            sink.BeginFigure(
                                                D2D_POINT_2F { x: tx(x), y: ty(y) },
                                                D2D1_FIGURE_BEGIN_HOLLOW,
                                            );
                                            figure_open = true;
                                        } else {
                                            sink.AddLine(D2D_POINT_2F { x: tx(x), y: ty(y) });
                                        }
                                    }
                                    PathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                                        if figure_open {
                                            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                                point1: D2D_POINT_2F { x: tx(x1), y: ty(y1) },
                                                point2: D2D_POINT_2F { x: tx(x2), y: ty(y2) },
                                                point3: D2D_POINT_2F { x: tx(x), y: ty(y) },
                                            });
                                        }
                                    }
                                    PathCmd::Close => {
                                        if figure_open {
                                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                                            figure_open = false;
                                        }
                                    }
                                }
                            }
                            if figure_open {
                                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                            }
                            let _ = sink.Close();
                            target.DrawGeometry(&geo, brush, sw, stroke_style);
                        }
                    }
                }
            }
        }
    }
}

fn attr_str<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{}=\"", key);
    let start = tag.find(&pat)? + pat.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn attr_f32(tag: &str, key: &str) -> Option<f32> {
    attr_str(tag, key)?.trim().parse::<f32>().ok()
}

fn parse_points(raw: &str) -> Vec<(f32, f32)> {
    let nums: Vec<f32> = raw
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok())
        .collect();
    nums.chunks_exact(2).map(|c| (c[0], c[1])).collect()
}

pub fn parse_svg_shapes(svg: &str) -> Vec<SvgShape> {
    let mut shapes = Vec::new();
    let mut rest = svg;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];

        if tag.starts_with("path ") {
            if let Some(d) = attr_str(tag, "d") {
                shapes.push(SvgShape::Path(parse_path_d(d)));
            }
        } else if tag.starts_with("circle ") {
            if let (Some(cx), Some(cy), Some(r)) = (
                attr_f32(tag, "cx"),
                attr_f32(tag, "cy"),
                attr_f32(tag, "r"),
            ) {
                shapes.push(SvgShape::Circle { cx, cy, r });
            }
        } else if tag.starts_with("rect ") {
            if let (Some(x), Some(y), Some(w), Some(h)) = (
                attr_f32(tag, "x"),
                attr_f32(tag, "y"),
                attr_f32(tag, "width"),
                attr_f32(tag, "height"),
            ) {
                let rx = attr_f32(tag, "rx").unwrap_or(0.0);
                shapes.push(SvgShape::Rect { x, y, w, h, rx });
            }
        } else if tag.starts_with("line ") {
            if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                attr_f32(tag, "x1"),
                attr_f32(tag, "y1"),
                attr_f32(tag, "x2"),
                attr_f32(tag, "y2"),
            ) {
                shapes.push(SvgShape::Line { x1, y1, x2, y2 });
            }
        } else if tag.starts_with("polyline ") {
            if let Some(p) = attr_str(tag, "points") {
                shapes.push(SvgShape::Polyline {
                    pts: parse_points(p),
                    closed: false,
                });
            }
        } else if tag.starts_with("polygon ") {
            if let Some(p) = attr_str(tag, "points") {
                shapes.push(SvgShape::Polyline {
                    pts: parse_points(p),
                    closed: true,
                });
            }
        }
    }
    shapes
}

#[derive(Debug)]
enum PathToken {
    Cmd(char),
    Num(f32),
}

fn tokenize_path(d: &str) -> Vec<PathToken> {
    let mut out = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_whitespace() || c == ',' {
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() {
            out.push(PathToken::Cmd(c));
            i += 1;
            continue;
        }
        let start = i;
        if c == '-' || c == '+' {
            i += 1;
        }
        let mut seen_dot = false;
        while i < bytes.len() {
            let ch = bytes[i] as char;
            if ch.is_ascii_digit() {
                i += 1;
            } else if ch == '.' && !seen_dot {
                seen_dot = true;
                i += 1;
            } else {
                break;
            }
        }
        if i > start {
            if let Ok(v) = d[start..i].parse::<f32>() {
                out.push(PathToken::Num(v));
            }
        } else {
            i += 1;
        }
    }
    out
}

pub fn parse_path_d(d: &str) -> Vec<PathCmd> {
    let tokens = tokenize_path(d);
    let mut cmds = Vec::new();
    let mut idx = 0;
    let mut cur = (0.0_f32, 0.0_f32);
    let mut start = (0.0_f32, 0.0_f32);
    let mut active_cmd = 'M';

    let next_num = |tokens: &[PathToken], i: &mut usize| -> Option<f32> {
        if let Some(PathToken::Num(v)) = tokens.get(*i) {
            *i += 1;
            Some(*v)
        } else {
            None
        }
    };

    while idx < tokens.len() {
        if let PathToken::Cmd(c) = tokens[idx] {
            active_cmd = c;
            idx += 1;
            if c == 'Z' || c == 'z' {
                cmds.push(PathCmd::Close);
                cur = start;
                continue;
            }
        }
        let rel = active_cmd.is_ascii_lowercase();
        match active_cmd.to_ascii_uppercase() {
            'M' => {
                let (Some(x), Some(y)) = (next_num(&tokens, &mut idx), next_num(&tokens, &mut idx)) else {
                    break;
                };
                cur = if rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                start = cur;
                cmds.push(PathCmd::MoveTo(cur.0, cur.1));
                active_cmd = if rel { 'l' } else { 'L' };
            }
            'L' => {
                let (Some(x), Some(y)) = (next_num(&tokens, &mut idx), next_num(&tokens, &mut idx)) else {
                    break;
                };
                cur = if rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                cmds.push(PathCmd::LineTo(cur.0, cur.1));
            }
            'H' => {
                let Some(x) = next_num(&tokens, &mut idx) else { break };
                cur.0 = if rel { cur.0 + x } else { x };
                cmds.push(PathCmd::LineTo(cur.0, cur.1));
            }
            'V' => {
                let Some(y) = next_num(&tokens, &mut idx) else { break };
                cur.1 = if rel { cur.1 + y } else { y };
                cmds.push(PathCmd::LineTo(cur.0, cur.1));
            }
            'C' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                ) else {
                    break;
                };
                let (ax1, ay1, ax2, ay2, ax, ay) = if rel {
                    (
                        cur.0 + x1,
                        cur.1 + y1,
                        cur.0 + x2,
                        cur.1 + y2,
                        cur.0 + x,
                        cur.1 + y,
                    )
                } else {
                    (x1, y1, x2, y2, x, y)
                };
                cur = (ax, ay);
                cmds.push(PathCmd::CubicTo(ax1, ay1, ax2, ay2, ax, ay));
            }
            'A' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                    next_num(&tokens, &mut idx),
                ) else {
                    break;
                };
                let target = if rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                arc_to_beziers(
                    cur,
                    target,
                    rx,
                    ry,
                    rot,
                    large != 0.0,
                    sweep != 0.0,
                    &mut cmds,
                );
                cur = target;
            }
            _ => break,
        }
    }
    cmds
}

/// Converts an SVG elliptical arc to cubic Bezier segments (W3C SVG F.6.5/F.6.6).
#[allow(clippy::too_many_arguments)]
fn arc_to_beziers(
    p0: (f32, f32),
    p1: (f32, f32),
    rx_in: f32,
    ry_in: f32,
    angle_deg: f32,
    large_arc: bool,
    sweep: bool,
    out: &mut Vec<PathCmd>,
) {
    if (p0.0 - p1.0).abs() < 1e-5 && (p0.1 - p1.1).abs() < 1e-5 {
        return;
    }
    let mut rx = rx_in.abs() as f64;
    let mut ry = ry_in.abs() as f64;
    if rx < 1e-5 || ry < 1e-5 {
        out.push(PathCmd::LineTo(p1.0, p1.1));
        return;
    }
    let phi = (angle_deg as f64).to_radians();
    let cos_phi = phi.cos();
    let sin_phi = phi.sin();

    let dx2 = (p0.0 as f64 - p1.0 as f64) / 2.0;
    let dy2 = (p0.1 as f64 - p1.1 as f64) / 2.0;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = rx2 * y1p2 + ry2 * x1p2;
    let factor = if den < 1e-9 {
        0.0
    } else {
        (num / den).sqrt() * if large_arc == sweep { -1.0 } else { 1.0 }
    };
    let cxp = factor * (rx * y1p / ry);
    let cyp = factor * (-ry * x1p / rx);

    let cx = cos_phi * cxp - sin_phi * cyp + (p0.0 as f64 + p1.0 as f64) / 2.0;
    let cy = sin_phi * cxp + cos_phi * cyp + (p0.1 as f64 + p1.1 as f64) / 2.0;

    let vec_angle = |ux: f64, uy: f64, vx: f64, vy: f64| -> f64 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt();
        let a = if len < 1e-9 {
            0.0
        } else {
            (dot / len).clamp(-1.0, 1.0).acos()
        };
        if ux * vy - uy * vx < 0.0 {
            -a
        } else {
            a
        }
    };

    let theta1 = vec_angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dtheta = vec_angle(
        (x1p - cxp) / rx,
        (y1p - cyp) / ry,
        (-x1p - cxp) / rx,
        (-y1p - cyp) / ry,
    );
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f64::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f64::consts::TAU;
    }

    let segs = (dtheta.abs() / (std::f64::consts::FRAC_PI_2)).ceil().max(1.0) as usize;
    let delta = dtheta / segs as f64;
    let alpha = (4.0 / 3.0) * (delta / 4.0).tan();

    let map_pt = |px: f64, py: f64| -> (f32, f32) {
        (
            (cx + cos_phi * rx * px - sin_phi * ry * py) as f32,
            (cy + sin_phi * rx * px + cos_phi * ry * py) as f32,
        )
    };

    for s in 0..segs {
        let t1 = theta1 + s as f64 * delta;
        let t2 = t1 + delta;
        let (sin1, cos1) = t1.sin_cos();
        let (sin2, cos2) = t2.sin_cos();
        let cp1 = map_pt(cos1 - alpha * sin1, sin1 + alpha * cos1);
        let cp2 = map_pt(cos2 + alpha * sin2, sin2 - alpha * cos2);
        let ep = map_pt(cos2, sin2);
        out.push(PathCmd::CubicTo(cp1.0, cp1.1, cp2.0, cp2.1, ep.0, ep.1));
    }
}

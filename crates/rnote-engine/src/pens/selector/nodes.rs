// Tap a stroke with the selector to edit geometry. A dragged lasso still
// uses the standard bounding-box controls. All edits use native Rnote
// geometry, so there is no special file format for editable points.
use super::{Selector, SelectorState};
use crate::{
    WidgetFlags,
    engine::EngineViewMut,
    store::StrokeKey,
    strokes::{Content, Stroke},
};
use kurbo::{ParamCurveNearest, Shape as _};
use p2d::bounding_volume::{Aabb, BoundingVolume};
use piet::RenderContext;
use rnote_compose::{
    Shape,
    penpath::Segment,
    shapes::{Polygon, Shapeable},
};
use std::time::Instant;

type V = na::Vector2<f64>;
#[derive(Clone, Debug)]
pub(super) struct Drag {
    index: usize,
    origin: V,
    preview: Option<Box<Stroke>>,
}

fn vertices(stroke: &Stroke) -> Vec<V> {
    match stroke {
        Stroke::ShapeStroke(s) => match &s.shape {
            Shape::Line(l) => vec![l.start, l.end],
            Shape::Arrow(a) => vec![a.start, a.tip],
            Shape::Polygon(p) => std::iter::once(p.start)
                .chain(p.path.iter().copied())
                .collect(),
            Shape::Polyline(p) => std::iter::once(p.start)
                .chain(p.path.iter().copied())
                .collect(),
            Shape::Rectangle(r) => r.outline_lines().map(|l| l.start).to_vec(),
            Shape::Ellipse(e) => {
                let (x, y) = (e.radii.x, e.radii.y);
                [V::new(x, 0.), V::new(0., y), V::new(-x, 0.), V::new(0., -y)]
                    .map(|v| e.transform.transform_point(v.into()).coords)
                    .to_vec()
            }
            Shape::QuadraticBezier(c) => vec![c.start, c.cp, c.end],
            Shape::CubicBezier(c) => vec![c.start, c.cp1, c.cp2, c.end],
        },
        Stroke::BrushStroke(b) => b
            .path
            .segments
            .last()
            .map(|s| vec![b.path.start.pos, s.end().pos])
            .unwrap_or_default(),
        _ => vec![],
    }
}

fn handles(stroke: &Stroke) -> Vec<V> {
    let mut pts = vertices(stroke);
    if pts.len() == 4
        && matches!(stroke,Stroke::ShapeStroke(s) if matches!(s.shape,Shape::Rectangle(_) | Shape::Polygon(_)))
    {
        // Midpoints move an entire edge, e.g. shear a square into a parallelogram.
        for i in 0..4 {
            pts.push((pts[i] + pts[(i + 1) % 4]) * 0.5);
        }
    }
    pts
}

pub(super) fn find(view: &EngineViewMut, pos: V) -> Option<StrokeKey> {
    let radius = 8. / view.camera.total_zoom();
    let near = Aabb::from_half_extents(pos.into(), V::repeat(radius));
    let p = kurbo::Point::new(pos.x, pos.y);
    let mut best = None;
    let mut distance = radius;
    for key in view
        .store
        .stroke_keys_as_rendered_intersecting_bounds(near)
        .into_iter()
        .rev()
    {
        let Some(stroke) = view.store.get_stroke_ref(key) else {
            continue;
        };
        let width = match stroke {
            Stroke::ShapeStroke(s) => s.style.stroke_width(),
            Stroke::BrushStroke(b) if !b.path.segments.is_empty() => b.style.stroke_width(),
            _ => continue,
        };
        let path = stroke.outline_path();
        let d = path
            .segments()
            .map(|s| s.nearest(p, 0.1).distance_sq)
            .fold(f64::INFINITY, f64::min)
            .sqrt()
            - width * 0.5;
        if d <= 0. {
            return Some(key);
        }
        if d < distance {
            best = Some(key);
            distance = d;
        } else if best.is_none()
            && matches!(stroke, Stroke::ShapeStroke(s) if s.style.fill_color().is_some())
            && path.contains(p)
        {
            best = Some(key);
        }
    }
    best
}

fn moved(source: &Stroke, index: usize, delta: V) -> Option<Box<Stroke>> {
    let mut output = Box::new(source.clone());
    match output.as_mut() {
        Stroke::ShapeStroke(s) => match &mut s.shape {
            Shape::Rectangle(_) | Shape::Polygon(_) => {
                let mut v = vertices(source);
                if index < v.len() {
                    v[index] += delta;
                } else if v.len() == 4 && index < 8 {
                    v[index - 4] += delta;
                    v[(index - 3) % 4] += delta;
                } else {
                    return None;
                }
                s.shape = Shape::Polygon(Polygon {
                    start: v[0],
                    path: v[1..].to_vec(),
                });
            }
            Shape::Ellipse(e) => {
                let local = e.transform.affine.try_inverse()? * delta;
                let axis = index % 2;
                let sign = if index < 2 { 1. } else { -1. };
                e.radii[axis] = (e.radii[axis] + sign * local[axis]).max(0.5);
            }
            Shape::Line(l) => *[&mut l.start, &mut l.end][index] += delta,
            Shape::Arrow(a) => *[&mut a.start, &mut a.tip][index] += delta,
            Shape::Polyline(p) => {
                if index == 0 {
                    p.start += delta
                } else {
                    p.path[index - 1] += delta
                }
            }
            Shape::QuadraticBezier(c) => *[&mut c.start, &mut c.cp, &mut c.end][index] += delta,
            Shape::CubicBezier(c) => {
                *[&mut c.start, &mut c.cp1, &mut c.cp2, &mut c.end][index] += delta
            }
        },
        Stroke::BrushStroke(b) => {
            // Map the path between the fixed and moving endpoint. Apply this
            // to control points too, leaving pressure and ink width intact.
            let ends = [b.path.start.pos, b.path.segments.last()?.end().pos];
            let pivot = ends[1 - index];
            let u = ends[index] - pivot;
            let v = u + delta;
            if u.norm() < 0.01 || v.norm() < 0.01 {
                return None;
            }
            let rot = na::Rotation2::new(v.y.atan2(v.x) - u.y.atan2(u.x));
            let ratio = v.norm() / u.norm();
            let map = |p: &mut V| *p = pivot + rot * (*p - pivot) * ratio;
            map(&mut b.path.start.pos);
            for seg in &mut b.path.segments {
                match seg {
                    Segment::LineTo { end } => map(&mut end.pos),
                    Segment::QuadBezTo { cp, end } => {
                        map(cp);
                        map(&mut end.pos);
                    }
                    Segment::CubBezTo { cp1, cp2, end } => {
                        map(cp1);
                        map(cp2);
                        map(&mut end.pos);
                    }
                }
            }
        }
        _ => return None,
    }
    let pts = vertices(&output);
    if pts.windows(2).any(|p| (p[1] - p[0]).norm() < 0.01) {
        return None;
    }
    Some(output)
}

pub(super) fn extent(stroke: &Stroke, zoom: f64) -> Aabb {
    let mut b = stroke.bounds();
    for p in vertices(stroke) {
        b.take_point(p.into());
    }
    b.loosened(12. / zoom)
}

pub(super) fn draw(
    stroke: &Stroke,
    cx: &mut piet_cairo::CairoRenderContext,
    zoom: f64,
) -> anyhow::Result<()> {
    let pts = handles(stroke);
    let blue = piet::Color::rgb8(22, 111, 225);
    let white = piet::Color::WHITE;
    stroke.draw_highlight(cx, zoom)?;
    cx.stroke(stroke.outline_path(), &blue, 1.5 / zoom);
    let n = vertices(stroke).len();
    for (i, p) in pts.iter().enumerate() {
        let c = kurbo::Point::new(p.x, p.y);
        if i >= n {
            let square = kurbo::Rect::from_center_size(c, (10. / zoom, 10. / zoom));
            cx.fill(square, &blue);
            cx.stroke(square, &white, 1.5 / zoom);
        } else {
            let node = kurbo::Circle::new(c, 6. / zoom);
            cx.fill(node, &white);
            cx.stroke(node, &blue, 2.4 / zoom);
        }
    }
    Ok(())
}

impl Selector {
    pub(super) fn node_stroke<'a>(&'a self, store: &'a crate::StrokeStore) -> Option<&'a Stroke> {
        let key = self.nodes?;
        if !matches!(&self.state, SelectorState::ModifySelection{selection,..} if selection.as_slice()==[key])
        {
            return None;
        }
        self.node_drag
            .as_ref()
            .and_then(|d| d.preview.as_deref())
            .or_else(|| store.get_stroke_ref(key))
    }

    // Direct manipulation uses its own short-lived preview. Keep the actual
    // pen, selection and undo history intact until the pointer is released.
    pub(crate) fn direct_at(
        store: &crate::StrokeStore,
        pos: V,
        zoom: f64,
        touch: bool,
        pen: &crate::pens::Pen,
    ) -> Option<Self> {
        use crate::pens::Pen;
        let radius = (if touch { 18. } else { 10. }) / zoom;
        let mut best = None;
        let mut nearest = f64::INFINITY;
        let keys = match pen {
            Pen::Selector(s) if s.nodes.is_some() && s.node_drag.is_none() => vec![s.nodes?],
            Pen::Selector(s) if !matches!(s.state, SelectorState::Idle) => return None,
            Pen::Brush(_) | Pen::Shaper(_) | Pen::Selector(_) => {
                let near = Aabb::from_half_extents(pos.into(), V::repeat(radius));
                store.stroke_keys_as_rendered_intersecting_bounds(near)
            }
            _ => return None,
        };
        let explicit = matches!(pen, Pen::Selector(s) if s.nodes.is_some());
        for key in keys.into_iter().rev() {
            let Some(stroke) = store.get_stroke_ref(key) else {
                continue;
            };
            // Ordinary handwriting should never block scrolling. Only include
            // brush strokes that are straight ruler lines or explicitly picked.
            if !explicit && !matches!(stroke, Stroke::ShapeStroke(_)) {
                let Stroke::BrushStroke(b) = stroke else {
                    continue;
                };
                let start = b.path.start.pos;
                let Some(last) = b.path.segments.last() else {
                    continue;
                };
                let chord = last.end().pos - start;
                let len = chord.norm();
                let on_line = |seg: &Segment| matches!(seg, Segment::LineTo { end } if chord.perp(&(end.pos - start)).abs() <= 0.01 * len);
                if len * zoom < 28.
                    || b.path.segments.len() < 2
                    || !b.path.segments.iter().all(on_line)
                {
                    continue;
                }
            }
            let pts = if explicit {
                handles(stroke)
            } else {
                vertices(stroke)
            };
            for (index, p) in pts.into_iter().enumerate() {
                let d = (p - pos).norm();
                // A fresh pen stroke may start exactly at a corner. Always
                // prefer the actual shape over superimposed brush strokes.
                let rank = if matches!(stroke, Stroke::ShapeStroke(_)) {
                    d
                } else {
                    d + 2. * radius
                };
                if d <= radius && rank < nearest {
                    nearest = rank;
                    best = Some((key, index, stroke.bounds()));
                }
            }
        }
        let (key, index, selection_bounds) = best?;
        Some(Self {
            state: SelectorState::ModifySelection {
                modify_state: Default::default(),
                selection: vec![key],
                selection_bounds,
            },
            nodes: Some(key),
            node_drag: Some(Drag {
                origin: pos,
                index,
                preview: None,
            }),
            pos: Some(pos),
        })
    }

    pub(crate) fn tip_on_handle(&self, view: &EngineViewMut, pos: V) -> bool {
        self.node_stroke(view.store).is_some_and(|stroke| {
            handles(stroke)
                .iter()
                .any(|pt| (pt - pos).norm() * view.camera.total_zoom() <= 14.)
        })
    }

    pub(crate) fn node_down(&mut self, pos: V, view: &mut EngineViewMut) -> bool {
        let Some(key) = self.nodes else {
            return false;
        };
        let zoom = view.camera.total_zoom();
        if let Some(drag) = self.node_drag.as_mut() {
            let delta = pos - drag.origin;
            drag.preview = view
                .store
                .get_stroke_ref(key)
                .filter(|_| delta.norm() * zoom > 1.5)
                .and_then(|source| moved(source, drag.index, delta));
            return true;
        }
        let Some(stroke) = self.node_stroke(view.store) else {
            self.nodes = None;
            return false;
        };
        if let Some((index, _)) = handles(stroke)
            .iter()
            .enumerate()
            .map(|(i, p)| (i, (pos - p).norm() * zoom))
            .filter(|(_, d)| *d <= 14.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            self.node_drag = Some(Drag {
                index,
                origin: pos,
                preview: None,
            });
            return true;
        }
        // Outside a handle, start a fresh tap or lasso immediately.
        view.store.set_selected(key, false);
        self.nodes = None;
        self.state = SelectorState::Idle;
        false
    }

    pub(crate) fn finish_node(&mut self, view: &mut EngineViewMut, now: Instant) -> WidgetFlags {
        let mut flags = WidgetFlags {
            redraw: true,
            ..Default::default()
        };
        if let Some(drag) = self.node_drag.take()
            && let Some(preview) = drag.preview
            && let Some(key) = self.nodes
            && let Some(stroke) = view.store.get_stroke_mut(key)
        {
            *stroke = *preview;
            view.store.update_geometry_for_stroke(key);
            if let SelectorState::ModifySelection {
                selection_bounds, ..
            } = &mut self.state
                && let Some(bounds) = view.store.bounds_for_strokes(&[key])
            {
                *selection_bounds = bounds;
            }
            flags |= view.document.resize_autoexpand(view.store, view.camera);
            view.store.regenerate_rendering_for_stroke(
                key,
                view.camera.viewport(),
                view.camera.image_scale(),
            );
            flags |= view.store.record(now);
            flags.store_modified = true;
        }
        flags
    }
}

// Recognition uses unfiltered input, independent of the freehand path builder.
use rnote_compose::{
    Shape, Transform,
    shapes::{Arrow, Ellipse, Line, Polygon, Rectangle},
};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant};

type V = na::Vector2<f64>;
const HOLD: Duration = Duration::from_millis(500);
const MIN_SIZE: f64 = 24.;
const STILL: f64 = 5.;
const SAMPLES: usize = 120;
const AXIS_SNAP_LIMIT: f64 = 5_f64.to_radians();
const RIGHT_ANGLE_LIMIT: f64 = 20_f64.to_radians();
const SIDE_RATIO: f64 = 0.90;

#[derive(Debug)]
pub(super) struct Trace {
    points: Vec<V>,
    rest: V,
    since: Instant,
    pending: bool,
}

impl Trace {
    pub fn new(start: V, now: Instant) -> Self {
        Self {
            points: vec![start],
            rest: start,
            since: now,
            pending: false,
        }
    }

    pub fn push(&mut self, pos: V, now: Instant, zoom: f64) -> bool {
        if self.points.len() >= 8192 || !pos.iter().all(|v| v.is_finite()) {
            self.pending = false;
            return false;
        }
        let moved = (pos - self.rest).norm() * zoom;
        if moved >= STILL {
            self.since = now;
            self.rest = pos;
            self.pending = true;
        }
        // Ignore small movements of the tip during the pause.
        if (pos - *self.points.last().unwrap()).norm() * zoom >= 1.5
            && (moved >= STILL
                || now.saturating_duration_since(self.since) < Duration::from_millis(70))
        {
            self.points.push(pos);
        }
        self.pending
    }

    pub fn poll(&mut self, now: Instant, zoom: f64) -> Option<Fit> {
        if !self.pending || now.saturating_duration_since(self.since) < HOLD {
            return None;
        }
        self.pending = false;
        recognize(&self.points, zoom)
    }

    pub fn waiting(&self) -> bool {
        self.pending
    }
}

#[derive(Debug)]
enum Kind {
    Line,
    Arrow { vector: V, head_first: bool },
    Oval { radii: V, angle: f64 },
    Box { half: V, angle: f64 },
    Polygon(Vec<V>),
}

#[derive(Debug)]
pub(super) struct Fit {
    origin: V,
    handle: V,
    kind: Kind,
}

// Measure the actual orientation in document coordinates, including the
// original drawing angle. Never accumulate corrections in the raw handle.
fn cardinal(angle: f64, enabled: bool) -> Option<f64> {
    let axis = (angle / FRAC_PI_2).round() * FRAC_PI_2;
    (enabled && (angle - axis).abs() <= AXIS_SNAP_LIMIT + 1e-12).then_some(axis)
}

fn polygon_rotation(vertices: &[V], center: V, rotation: f64) -> f64 {
    let n = vertices.len();
    let mut correction = f64::INFINITY;
    let mut consider = |v: V| {
        let angle = v.y.atan2(v.x) + rotation;
        if let Some(axis) = cardinal(angle, true)
            && (axis - angle).abs() < correction.abs()
        {
            correction = axis - angle;
        }
    };
    if matches!(n, 5 | 10) {
        // All five tips, skipping the valleys of an outlined star.
        for &v in vertices.iter().step_by(n / 5) {
            consider(v - center);
        }
    } else {
        for i in 0..n {
            consider(vertices[(i + 1) % n] - vertices[i]);
        }
        if n == 4
            && ((vertices[1] - vertices[0]).norm() - (vertices[2] - vertices[1]).norm()).abs()
                < 1e-7
        {
            consider(vertices[2] - vertices[0]);
            consider(vertices[3] - vertices[1]);
        }
    }
    if correction.is_finite() {
        rotation + correction
    } else {
        rotation
    }
}

impl Fit {
    pub fn initial_pointer(&self) -> V {
        self.handle
    }

    pub fn shape(&self, pointer: V, snap: bool) -> Shape {
        let start = self.handle - self.origin;
        let next = pointer - self.origin;
        let scale = (next.norm() / start.norm()).clamp(0.04, 20.);
        let rotation = next.y.atan2(next.x) - start.y.atan2(start.x);
        let adjusted = |angle: f64| cardinal(angle, snap).unwrap_or(angle);
        let transform = |angle| Transform::new_w_isometry(na::Isometry2::new(self.origin, angle));
        let endpoint = |angle: f64, length: f64| {
            let direction = match cardinal(angle, snap) {
                Some(axis) => V::new(axis.cos().round(), axis.sin().round()),
                None => V::new(angle.cos(), angle.sin()),
            };
            self.origin + direction * (length * scale)
        };
        match &self.kind {
            Kind::Line => Shape::Line(Line::new(
                self.origin,
                endpoint(next.y.atan2(next.x), start.norm()),
            )),
            Kind::Arrow { vector, head_first } => {
                // The pen often rests on a wing. Rotate and scale the original
                // shaft relative to that grip, keeping the arrowhead on axis.
                let end = endpoint(vector.y.atan2(vector.x) + rotation, vector.norm());
                Shape::Arrow(if *head_first {
                    Arrow::new(end, self.origin)
                } else {
                    Arrow::new(self.origin, end)
                })
            }
            Kind::Oval { radii, angle } => Shape::Ellipse(Ellipse {
                radii: radii * scale,
                transform: transform(if radii.x == radii.y {
                    0.
                } else {
                    adjusted(angle + rotation)
                }),
            }),
            Kind::Box { half, angle } => {
                let mut rect = Rectangle::from_half_extents(self.origin, half * scale);
                rect.transform = transform(adjusted(angle + rotation));
                Shape::Rectangle(rect)
            }
            Kind::Polygon(vertices) => {
                let turn = na::Rotation2::new(if snap {
                    polygon_rotation(vertices, self.origin, rotation)
                } else {
                    rotation
                });
                let apply = |p: &V| self.origin + turn * (p - self.origin) * scale;
                let mut poly = Polygon::new(apply(&vertices[0]));
                poly.extend(vertices[1..].iter().map(apply));
                Shape::Polygon(poly)
            }
        }
    }
}

// Resampling by length gives equal weight to all sides, even if the user
// pauses on corners or moves at different speeds along the outline.
fn sample(path: &[V], length: f64) -> Vec<V> {
    let mut result = Vec::with_capacity(SAMPLES);
    let mut index = 0;
    let mut walked = 0.;
    for i in 0..SAMPLES {
        let target = length * i as f64 / SAMPLES as f64;
        while index + 1 < path.len() {
            let from = path[index];
            let diff = path[index + 1] - from;
            let step = diff.norm();
            if step > 0. && walked + step >= target {
                result.push(from + diff * ((target - walked) / step));
                break;
            }
            walked += step;
            index += 1;
        }
    }
    result
}

fn recognize(path: &[V], zoom: f64) -> Option<Fit> {
    let a = *path.first()?;
    let b = *path.last()?;
    let chord = b - a;
    let len = chord.norm();
    let length: f64 = path.windows(2).map(|p| (p[1] - p[0]).norm()).sum();
    if !length.is_finite() || length * zoom < MIN_SIZE {
        return None;
    }
    // Test an open stroke before fitting a line: a small head on a long
    // shaft can fit completely inside the line's tolerance.
    if path.len() >= 3 && len > 0.20 * length {
        for head_first in [false, true] {
            if let Some(fit) = arrow(path, length, zoom, head_first) {
                return Some(fit);
            }
        }
    }
    if len * zoom >= MIN_SIZE && length <= 1.30 * len {
        let normal = V::new(-chord.y, chord.x) / len;
        let tolerance = (0.10 * len).max(3.5 / zoom);
        if path.iter().all(|p| (p - a).dot(&normal).abs() <= tolerance) {
            return Some(Fit {
                origin: a,
                handle: b,
                kind: Kind::Line,
            });
        }
    }
    // Permit a small gap or overshoot, but do not close an open V or a large arc.
    if path.len() < 4 || len > 0.20 * length {
        return None;
    }
    let mut closed = path.to_vec();
    closed.push(a);
    let perimeter = length + len;
    let points = sample(&closed, perimeter);
    if points.len() != SAMPLES {
        return None;
    }
    let center = points.iter().copied().sum::<V>() / SAMPLES as f64;
    let radius = points.iter().map(|p| (p - center).norm()).sum::<f64>() / SAMPLES as f64;
    if 2. * radius * zoom < MIN_SIZE || len > 1.20 * radius || (b - center).norm() < 0.19 * radius {
        return None;
    }
    let ratio = perimeter / (TAU * radius);
    if ratio > 1.31
        && let Some(fit) = star(&points, center, b)
    {
        return Some(fit);
    }
    // The extra closure allowance belongs exclusively to stars.
    if len > 0.16 * length || len > 0.88 * radius || !(0.88..=1.48).contains(&ratio) {
        return None;
    }
    let oval = ellipse(&points, center, b, zoom);
    let (tri, quad) = corners(&points);
    let mut best = oval;
    // Compare the residuals relative to radius, so a slanted or elongated
    // quadrilateral does not lose to an ellipse just because its inradius is small.
    for indices in [tri, quad] {
        if let Some((score, fit)) = polygon(&points, &indices, b, zoom, radius)
            && best.as_ref().is_none_or(|(err, _)| score < *err)
        {
            best = Some((score, fit));
        }
    }
    best.map(|(_, fit)| fit)
}

fn cross(a: V, b: V) -> f64 {
    a.x * b.y - a.y * b.x
}

// Inspect one continuous trace from its tail, even for a head drawn first.
// Measure the wings in screen pixels and relative to the shaft, so a quick
// uneven V, a triangular loop and a retraced tip can all form the same arrow.
fn arrow(path: &[V], length: f64, zoom: f64, head_first: bool) -> Option<Fit> {
    let at = |i: usize| path[if head_first { path.len() - 1 - i } else { i }];
    let tail = at(0);
    let distance = |i| (at(i) - tail).norm_squared();
    let apex = (1..path.len()).max_by(|&a, &b| distance(a).total_cmp(&distance(b)))?;
    let tip = at(apex);
    let shaft = tip - tail;
    let span = shaft.norm() * zoom;
    if span < MIN_SIZE || length * zoom > 3.4 * span {
        return None;
    }

    let axis = shaft.normalize();
    let min_back = (0.035 * span).clamp(3., 7.);
    let min_side = (0.025 * span).clamp(2.5, 5.);
    let mut progress = 0_f64;
    let mut retreat = 0_f64;
    let mut left = 0_f64;
    let mut right = 0_f64;
    let mut fold = V::zeros();
    for i in 1..path.len() {
        let p = (at(i) - tail) * zoom;
        let along = axis.dot(&p);
        let side = cross(axis, p);
        let back = span - along;
        progress = progress.max(along);
        if along < 0.54 * span {
            // Keep the shaft roughly straight and the return strokes confined
            // to the head. This also excludes open polygons and check marks.
            if side.abs() > (0.10 * span).max(3.5) || progress - along > 0.09 * span {
                return None;
            }
            continue;
        }
        if side.abs() > 0.36 * span {
            return None;
        }
        retreat = retreat.max(progress - along);
        if back >= min_back * 0.6 && side.abs() >= 0.15 * back && side.abs() <= 3. * back {
            left = left.max(side);
            right = right.max(-side);
        }
        if i > apex && back * back + side * side > fold.norm_squared() {
            fold = V::new(back, side.abs());
        }
    }
    // A straight line with jitter has no deliberate change of direction.
    let wings = left.min(right) >= min_side && left + right >= 2.6 * min_side;
    // Also allow a single short, clearly angled barb at the end of a shaft.
    // Do not turn a short upstroke followed by a long line into an arrow.
    let barb = !head_first
        && fold.norm() <= 0.34 * span
        && fold.x >= (0.06 * span).clamp(5., 11.)
        && fold.y >= (0.055 * span).clamp(4.5, 9.)
        && (0.34 * fold.x..=1.7 * fold.x).contains(&fold.y);
    if retreat < min_back || !(wings || barb) {
        return None;
    }
    Some(Fit {
        origin: if head_first { tip } else { tail },
        handle: *path.last()?,
        kind: Kind::Arrow {
            vector: if head_first { -shaft } else { shaft },
            head_first,
        },
    })
}

// Area moments are independent of starting position and drawing speed. They
// provide a stable orientation even if the longest chord is drawn at a slant.
fn ellipse(points: &[V], center: V, handle: V, zoom: f64) -> Option<(f64, Fit)> {
    let mut area = 0.;
    let mut first = V::zeros();
    let mut second = na::Matrix2::<f64>::zeros();
    for i in 0..SAMPLES {
        let p = points[i] - center;
        let q = points[(i + 1) % SAMPLES] - center;
        let w = cross(p, q);
        area += w;
        first += (p + q) * (w / 3.);
        second +=
            (p * p.transpose() + q * q.transpose() + (p + q) * (p + q).transpose()) * (w / 12.);
    }
    if area.abs() * zoom * zoom < 100. {
        return None;
    }
    let shift = first / area;
    let origin = center + shift;
    let cov = second / area - shift * shift.transpose();
    let angle = 0.5 * (2. * cov[(0, 1)]).atan2(cov[(0, 0)] - cov[(1, 1)]);
    let rot = na::Rotation2::new(angle);
    let local = rot.matrix().transpose() * cov * rot.matrix();
    let mut radii = local.diagonal().map(|v| 2. * v.max(0.).sqrt());
    if radii.y * zoom < 6. || radii.y < 0.16 * radii.x {
        return None;
    }
    let mut err = 0.;
    let mut largest: f64 = 0.;
    let inv = rot.inverse();
    for p in points {
        let q = (inv * (p - origin)).component_div(&radii);
        let delta = (q.norm() - 1.).abs();
        err += delta * delta;
        largest = largest.max(delta);
    }
    let score = (err / SAMPLES as f64).sqrt();
    if score > 0.17 || largest > 0.47 {
        return None;
    }
    // A somewhat egg-shaped circle is normally intended to be round.
    if radii.y >= 0.76 * radii.x {
        radii = V::repeat((radii.x + radii.y) * 0.5);
    }
    Some((
        score,
        Fit {
            origin,
            handle,
            kind: Kind::Oval { radii, angle },
        },
    ))
}

fn dist_sq(p: V, a: V, b: V) -> f64 {
    let d = b - a;
    let t = ((p - a).dot(&d) / d.norm_squared().max(1e-16)).clamp(0., 1.);
    (p - a - d * t).norm_squared()
}

// Simplify the closed trace by repeatedly merging the two edges with the
// smallest combined fitting error. There is no special corner at pen-down.
fn corners(points: &[V]) -> (Vec<usize>, Vec<usize>) {
    let mut indices: Vec<_> = (0..SAMPLES).collect();
    let mut quad = Vec::new();
    while indices.len() > 3 {
        let n = indices.len();
        if n == 4 {
            quad = indices.clone();
        }
        let cost = |i: usize| {
            let from = indices[(i + n - 1) % n];
            let to = indices[(i + 1) % n];
            let steps = (to + SAMPLES - from) % SAMPLES;
            (1..steps)
                .map(|k| dist_sq(points[(from + k) % SAMPLES], points[from], points[to]))
                .sum::<f64>()
        };
        let idx = (0..n)
            .map(|i| (i, cost(i)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0;
        indices.remove(idx);
    }
    (indices, quad)
}

// The true corner can lie between two samples. Regress position against arc
// length on the interior of each side to avoid rounding the angle at the tips.
fn side_direction(points: &[V], from: usize, to: usize) -> V {
    let steps = (to + SAMPLES - from) % SAMPLES;
    let trim = (steps / 8).max(1);
    let mut slope = V::zeros();
    for k in trim..=steps.saturating_sub(trim) {
        slope += (points[(from + k) % SAMPLES] - points[from]) * (k as f64 - steps as f64 / 2.);
    }
    slope
        .try_normalize(1e-10)
        .unwrap_or_else(|| points[to] - points[from])
}

// Split the angular correction equally between the two sides. This is a
// property of the outline and works independently of its rotation on the page.
fn right_axes(a: V, b: V) -> Option<(V, V)> {
    let a = a.try_normalize(1e-10)?;
    let b = b.try_normalize(1e-10)?;
    if a.dot(&b).abs() > RIGHT_ANGLE_LIMIT.sin() + 1e-12 {
        return None;
    }
    let sign = cross(a, b).signum();
    let x = (a + V::new(b.y, -b.x) * sign).normalize();
    Some((x, V::new(-x.y, x.x) * sign))
}

fn paired_lengths(a: f64, b: f64) -> V {
    if a.min(b) >= SIDE_RATIO * a.max(b) {
        V::repeat((a + b) * 0.5)
    } else {
        V::new(a, b)
    }
}

fn right_angle_shape(points: &[V], indices: &[usize], v: &[V], origin: V) -> Option<Kind> {
    let n = v.len();
    let edge = |i: usize| side_direction(points, indices[i], indices[(i + 1) % n]);
    if n == 4 {
        // Use both pairs of opposite sides, even if they are not quite parallel.
        let (axis, _) = right_axes(edge(0) - edge(2), edge(1) - edge(3))?;
        let half = paired_lengths((v[1] - v[0]).norm(), (v[3] - v[0]).norm()) * 0.5;
        return Some(Kind::Box {
            half,
            angle: axis.y.atan2(axis.x),
        });
    }

    // Two corners can qualify. Choose the one closest to 90° regardless of
    // which corner the pen started at.
    let edges = [edge(0), edge(1), edge(2)];
    let deviation = |i: usize| (edges[i].angle(&edges[(i + 2) % 3]) - FRAC_PI_2).abs();
    let corner = (0..3).min_by(|&a, &b| deviation(a).total_cmp(&deviation(b)))?;
    let next = (corner + 1) % 3;
    let prev = (corner + 2) % 3;
    let (x, y) = right_axes(edges[corner], -edges[prev])?;
    // Only the two legs can be equal in a right triangle. Preserve the
    // centroid, winding and original vertex order during adjustment.
    let lengths = paired_lengths((v[next] - v[corner]).norm(), (v[prev] - v[corner]).norm());
    let (u, w) = (x * lengths.x, y * lengths.y);
    let mut tri = v.to_vec();
    tri[corner] = origin - (u + w) / 3.;
    tri[next] = tri[corner] + u;
    tri[prev] = tri[corner] + w;
    Some(Kind::Polygon(tri))
}

// Apply symmetry after scoring, so it cannot make a rejected outline pass.
fn regularize(v: &mut [V], origin: V) {
    if v.len() == 4 {
        let u = (v[1] - v[0]) * 0.5;
        let w = (v[3] - v[0]) * 0.5;
        if u.norm().min(w.norm()) >= SIDE_RATIO * u.norm().max(w.norm()) {
            let half = (u.norm() + w.norm()) * 0.5;
            let (u, w) = (u.normalize() * half, w.normalize() * half);
            v.copy_from_slice(&[
                origin - u - w,
                origin + u - w,
                origin + u + w,
                origin - u + w,
            ]);
        }
    } else if v.len() == 3 {
        let similarity = |i: usize| {
            let a = (v[i] - v[(i + 1) % 3]).norm();
            let b = (v[i] - v[(i + 2) % 3]).norm();
            a.min(b) / a.max(b)
        };
        let apex = (0..3)
            .max_by(|&a, &b| similarity(a).total_cmp(&similarity(b)))
            .unwrap();
        if similarity(apex) < SIDE_RATIO {
            return;
        }
        // Keep base length, direction, height and centroid. Only remove the
        // component of the apex offset parallel to the base.
        let (i, j) = ((apex + 1) % 3, (apex + 2) % 3);
        let base = (v[j] - v[i]).normalize();
        let delta = base * (v[apex] - (v[i] + v[j]) * 0.5).dot(&base);
        v[apex] -= delta * (2. / 3.);
        v[i] += delta / 3.;
        v[j] += delta / 3.;
    }
}

fn polygon(
    points: &[V],
    indices: &[usize],
    handle: V,
    zoom: f64,
    radius: f64,
) -> Option<(f64, Fit)> {
    let mut v: Vec<V> = indices.iter().map(|&i| points[i]).collect();
    let n = v.len();
    let origin = v.iter().copied().sum::<V>() / n as f64;
    let u = (v[1] - v[0]) * 0.5;
    let w = (v[n - 1] - v[0]) * 0.5;
    if u.norm().min(w.norm()) * zoom < 6. || (handle - origin).norm() * zoom < 3. {
        return None;
    }
    if n == 4 {
        // Average opposite edges to make them exactly parallel.
        let u = (u + (v[2] - v[3]) * 0.5) * 0.5;
        let w = (w + (v[2] - v[1]) * 0.5) * 0.5;
        if u.norm().min(w.norm()) * zoom < 6. || cross(u, w).abs() < 0.32 * u.norm() * w.norm() {
            return None;
        }
        v = vec![
            origin - u - w,
            origin + u - w,
            origin + u + w,
            origin - u + w,
        ];
    }
    let mut area = 0.;
    let mut length = 0.;
    for i in 0..n {
        let p = v[i];
        let q = v[(i + 1) % n];
        area += cross(p - origin, q - origin);
        length += (q - p).norm();
    }
    let inner = area.abs() / length;
    if inner * zoom < 5. || inner < 0.030 * length {
        return None;
    }
    let mut err = 0.;
    let mut worst: f64 = 0.;
    for &p in points {
        let d = (0..n)
            .map(|i| dist_sq(p, v[i], v[(i + 1) % n]))
            .fold(f64::INFINITY, f64::min);
        err += d;
        worst = worst.max(d);
    }
    let rms = (err / SAMPLES as f64).sqrt();
    if rms > 0.165 * inner || worst.sqrt() > 0.46 * inner {
        return None;
    }
    let kind = right_angle_shape(points, indices, &v, origin).unwrap_or_else(|| {
        regularize(&mut v, origin);
        Kind::Polygon(v)
    });
    Some((
        rms / radius,
        Fit {
            origin,
            handle,
            kind,
        },
    ))
}

// Match both a five-point outline and the five crossed strokes of a one-line
// pentagram. Search all phases and directions; rotation and scale have an
// analytic least-squares solution at each phase.
fn star(points: &[V], origin: V, handle: V) -> Option<Fit> {
    let trace: Vec<_> = points.iter().map(|p| p - origin).collect();
    let power = trace.iter().map(V::norm_squared).sum::<f64>();
    let mut best = None;
    // Uneven points and different arm lengths shift the phase of a hand-drawn star.
    let mut best_error = 0.35_f64.powi(2);
    for n in [5, 10] {
        let vertices: Vec<V> = (0..n)
            .map(|i| {
                let angle = TAU * i as f64 * if n == 5 { 0.4 } else { 0.1 };
                let r = if n == 10 && i % 2 == 1 { 0.42 } else { 1. };
                V::new(angle.cos(), angle.sin()) * r
            })
            .collect();
        let model: Vec<V> = (0..SAMPLES)
            .map(|i| {
                let j = i * n / SAMPLES;
                vertices[j].lerp(
                    &vertices[(j + 1) % n],
                    (i * n % SAMPLES) as f64 / SAMPLES as f64,
                )
            })
            .collect();
        let energy = model.iter().map(V::norm_squared).sum::<f64>();
        for dir in [1, SAMPLES - 1] {
            for offset in 0..SAMPLES / 5 {
                let mut dot = 0.;
                let mut det = 0.;
                for (i, p) in trace.iter().enumerate() {
                    let q = model[(offset + i * dir) % SAMPLES];
                    dot += q.dot(p);
                    det += cross(q, *p);
                }
                let err = 1. - (dot * dot + det * det) / (energy * power);
                if err < best_error {
                    if err > 0.245_f64.powi(2) && n == 10 {
                        // Require at least four genuine valleys between tips, to
                        // avoid mistaking wavy circles and polygons for stars.
                        let at = |i: usize| {
                            let j = ((i + SAMPLES - offset) * dir) % SAMPLES;
                            trace[j].norm()
                        };
                        let step = SAMPLES / 5;
                        let valleys = (0..5)
                            .filter(|k| {
                                let i = k * step;
                                let peak = (at(i) + at(i + step)) * 0.5;
                                (step / 4..=3 * step / 4).any(|s| at(i + s) < 0.80 * peak)
                            })
                            .count();
                        if valleys < 4 {
                            continue;
                        }
                    }
                    let rot = na::Rotation2::new(det.atan2(dot));
                    let scale = dot.hypot(det) / energy;
                    let mapped = vertices.iter().map(|v| origin + rot * v * scale).collect();
                    best_error = err;
                    best = Some(Fit {
                        origin,
                        handle,
                        kind: Kind::Polygon(mapped),
                    });
                }
            }
        }
    }
    best
}

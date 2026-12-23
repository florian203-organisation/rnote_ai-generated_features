// Strokes reach the drawing surface along both edges. For fingers the
// complete ruler, including the scale, is a touch target.
use crate::RnCanvas;
use gtk4::{gdk, glib, glib::clone, graphene, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, TAU};

type V = na::Vector2<f64>;
const EDGE: f64 = 38.;
const TOLERANCE: f64 = 16.;
const MIN_HALF: f64 = 104.;

#[derive(Default, Debug)]
struct Contacts {
    points: Vec<(gdk::EventSequence, V)>,
    origin: V,
    separation: f64,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    Move(V),
    Turn { initial: f64, start: V },
}

mod imp {
    use super::*;
    #[derive(Debug, Default)]
    pub(crate) struct RnRuler {
        pub(super) center: Cell<Option<V>>,
        pub(super) angle: Cell<f64>,
        pub(super) length: Cell<Option<f64>>,
        pub(super) pinch: Cell<Option<f64>>,
        pub(super) contacts: RefCell<Contacts>,
        pub(super) mm: Cell<f64>,
        pub(super) drag: Cell<Option<Drag>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RnRuler {
        const NAME: &'static str = "RnRuler";
        type Type = super::RnRuler;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for RnRuler {
        fn constructed(&self) {
            self.parent_constructed();
            let ruler = self.obj();
            let gesture = gtk4::GestureDrag::new();
            gesture.connect_drag_begin(clone!(
                #[weak]
                ruler,
                move |gesture, x, y| {
                    gesture.set_state(gtk4::EventSequenceState::Claimed);
                    ruler.begin_drag(V::new(x, y));
                }
            ));
            gesture.connect_drag_update(clone!(
                #[weak]
                ruler,
                move |_, x, y| ruler.move_drag(V::new(x, y))
            ));
            gesture.connect_drag_end(clone!(
                #[weak]
                ruler,
                move |_, x, y| {
                    ruler.move_drag(V::new(x, y));
                    ruler.imp().drag.set(None);
                }
            ));
            ruler.add_controller(gesture);
            // GTK runs widget ticks only while mapped. Watch the active document
            // so temporary pinch zoom, tab changes and format edits all rescale.
            ruler.add_tick_callback(|ruler, _| {
                if let Some(window) = ruler.root().and_downcast::<crate::RnAppWindow>()
                    && let Some(canvas) = window.active_tab_canvas()
                {
                    let engine = canvas.engine_ref();
                    let mm =
                        engine.document.config.format.dpi() * engine.camera.total_zoom() / 25.4;
                    if mm.is_finite() && mm > 0. && ruler.imp().mm.replace(mm) != mm {
                        ruler.queue_draw();
                    }
                }
                glib::ControlFlow::Continue
            });
        }
    }
    impl WidgetImpl for RnRuler {
        fn unmap(&self) {
            self.contacts.take();
            self.obj().end_pinch();
            self.parent_unmap();
        }

        fn contains(&self, x: f64, y: f64) -> bool {
            let ruler = self.obj();
            let p = ruler.local(V::new(x, y));
            p.x.abs() <= ruler.half() && p.y.abs() < EDGE - TOLERANCE
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let ruler = self.obj();
            let cr = snapshot.append_cairo(&graphene::Rect::new(
                0.,
                0.,
                ruler.width() as f32,
                ruler.height() as f32,
            ));
            if let Err(e) = ruler.paint(&cr) {
                tracing::warn!("Lineal konnte nicht gezeichnet werden: {e}");
            }
        }
    }
}

glib::wrapper! {
    pub(crate) struct RnRuler(ObjectSubclass<imp::RnRuler>)
        @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Contacts {
    fn begin_resize(&mut self, ruler: &RnRuler) {
        self.separation = (self.points[1].1 - self.points[0].1).norm().max(1.);
        ruler.begin_pinch();
    }
}

impl RnRuler {
    // A zoom gesture on the ruler widget alone loses the second touch if
    // GTK picks the canvas at the scale, or outside a short ruler. Capture
    // just the sequences that started on the ruler at their common parent.
    pub(crate) fn setup_touch(&self, overlay: &gtk4::Overlay) {
        use gdk::EventType as E;
        use glib::Propagation::{Proceed, Stop};
        let input = gtk4::EventControllerLegacy::builder()
            .name("ruler_touch")
            .propagation_phase(gtk4::PropagationPhase::Capture)
            .build();
        input.connect_event(clone!(
            #[weak(rename_to=ruler)]
            self,
            #[weak]
            overlay,
            #[upgrade_or]
            Proceed,
            move |_, event| {
                let kind = event.event_type();
                if !matches!(
                    kind,
                    E::TouchBegin | E::TouchUpdate | E::TouchEnd | E::TouchCancel
                ) || !ruler.is_mapped()
                    || event.device_tool().is_some()
                {
                    return Proceed;
                }
                let seq = event.event_sequence();
                let mut contacts = ruler.imp().contacts.borrow_mut();
                let index = contacts.points.iter().position(|(id, _)| *id == seq);
                if kind != E::TouchBegin && index.is_none() {
                    return Proceed;
                }
                if let Some(i) = index
                    && matches!(kind, E::TouchEnd | E::TouchCancel)
                {
                    contacts.points.remove(i);
                    // The last finger often lifts a little later. Never turn
                    // its trailing movement into a new move or rotation.
                    ruler.end_pinch();
                    if contacts.points.len() == 2 {
                        contacts.begin_resize(&ruler);
                    }
                    return Stop;
                }
                let Some(native) = event.surface().and_then(|s| gtk4::Native::for_surface(&s))
                else {
                    return Proceed;
                };
                let Some((x, y)) = event.position() else {
                    return Proceed;
                };
                let (dx, dy) = native.surface_transform();
                let point = graphene::Point::new((x - dx) as f32, (y - dy) as f32);
                let Some(pt) = native.compute_point(&ruler, &point) else {
                    return Proceed;
                };
                let p = V::new(pt.x() as f64, pt.y() as f64);
                if kind == E::TouchBegin {
                    if contacts.points.is_empty() {
                        let local = ruler.local(p);
                        if local.x.abs() > ruler.half() || local.y.abs() > EDGE {
                            return Proceed;
                        }
                        // Toolbars, sticker placement and buttons on top win.
                        let Some(hit) = native.compute_point(&overlay, &point).and_then(|q| {
                            overlay.pick(q.x() as f64, q.y() as f64, gtk4::PickFlags::DEFAULT)
                        }) else {
                            return Proceed;
                        };
                        if hit != ruler && !hit.is::<RnCanvas>() {
                            return Proceed;
                        }
                        contacts.origin = p;
                        ruler.begin_drag(p);
                    }
                    contacts.points.push((seq, p));
                    if contacts.points.len() == 2 {
                        contacts.begin_resize(&ruler);
                    }
                } else if let Some(i) = index {
                    contacts.points[i].1 = p;
                    match contacts.points.len() {
                        1 => {
                            let delta = p - contacts.origin;
                            if delta.norm() > 2. {
                                ruler.move_drag(delta);
                            }
                        }
                        2 => {
                            let gap = (contacts.points[1].1 - contacts.points[0].1).norm();
                            ruler.pinch(gap / contacts.separation);
                        }
                        _ => {}
                    }
                }
                Stop
            }
        ));
        overlay.add_controller(input);
    }

    pub(crate) fn half(&self) -> f64 {
        self.imp().length.get().unwrap_or_else(|| {
            (0.46 * f64::from(self.width().min(self.height()))).clamp(135., 440.)
        })
    }

    // Stop at the farther edge along the current axis. This covers the
    // entire viewport even off centre, and avoids invisible extra length
    // that would have to be pinched away again before anything shrank.
    fn max_half(&self) -> f64 {
        let c = self.center();
        let a = self.imp().angle.get();
        let ray = V::new(a.cos(), a.sin());
        let size = V::new(self.width() as f64, self.height() as f64);
        let edge = |sign: f64| {
            (0..2)
                .filter_map(|i| {
                    let d = sign * ray[i];
                    if d.abs() < 1e-6 {
                        return None;
                    }
                    Some(if d > 0. {
                        (size[i] - c[i]) / d
                    } else {
                        -c[i] / d
                    })
                })
                .fold(f64::INFINITY, f64::min)
        };
        edge(1.).max(edge(-1.)).max(MIN_HALF)
    }

    pub(crate) fn begin_pinch(&self) {
        self.imp().drag.set(None);
        self.imp().pinch.set(Some(self.half()));
    }

    pub(crate) fn pinch(&self, scale: f64) {
        if let Some(start) = self.imp().pinch.get()
            && scale.is_finite()
            && scale > 0.
        {
            let half = (start * scale).clamp(MIN_HALF, self.max_half());
            self.imp().length.set(Some(half));
            self.queue_draw();
        }
    }

    pub(crate) fn end_pinch(&self) {
        self.imp().pinch.set(None);
        self.imp().drag.set(None);
    }

    pub(crate) fn mm(&self) -> f64 {
        self.imp().mm.get()
    }

    // Keep the turning handles within reach even if the ends extend offscreen.
    fn grip(&self, sign: f64) -> f64 {
        let c = self.center();
        let a = self.imp().angle.get();
        let ray = V::new(a.cos(), a.sin()) * sign;
        let mut d = self.half() - 32.;
        for (center, direction, size, inset) in [
            (c.x, ray.x, f64::from(self.width()), 82.),
            (c.y, ray.y, f64::from(self.height()), 96.),
        ] {
            if direction.abs() > 0.001 {
                let edge = if direction < 0. { inset } else { size - inset };
                d = d.min((edge - center) / direction);
            }
        }
        sign * d.max(70.)
    }

    pub(crate) fn center(&self) -> V {
        let w = f64::from(self.width()).max(1.);
        let h = f64::from(self.height()).max(1.);
        let p = self.imp().center.get().unwrap_or(V::new(0.5, 0.53));
        V::new(w * p.x, h * p.y)
    }

    fn local(&self, p: V) -> V {
        na::Rotation2::new(-self.imp().angle.get()) * (p - self.center())
    }

    pub(crate) fn begin_drag(&self, p: V) {
        if self.imp().pinch.get().is_some() {
            return;
        }
        let x = self.local(p).x;
        let mode = if (x - self.grip(x.signum())).abs() <= 28. || x.abs() >= self.half() - 56. {
            Drag::Turn {
                initial: self.imp().angle.get(),
                start: p - self.center(),
            }
        } else {
            Drag::Move(self.center())
        };
        self.imp().drag.set(Some(mode));
    }

    pub(crate) fn move_drag(&self, delta: V) {
        match self.imp().drag.get() {
            Some(Drag::Move(from)) => {
                let p = from + delta;
                let limit = |v: f64, size: i32| {
                    let s = f64::from(size).max(1.);
                    let gap = (52. / s).min(0.5);
                    (v / s).clamp(gap, 1. - gap)
                };
                self.imp().center.set(Some(V::new(
                    limit(p.x, self.width()),
                    limit(p.y, self.height()),
                )));
            }
            Some(Drag::Turn { initial, start }) => {
                let now = start + delta;
                if now.norm() < 12. {
                    return;
                }
                let angle = initial + now.y.atan2(now.x) - start.y.atan2(start.x);
                let axis = (angle / FRAC_PI_2).round() * FRAC_PI_2;
                self.imp()
                    .angle
                    .set(if (angle - axis).abs() <= 2_f64.to_radians() {
                        axis
                    } else {
                        angle
                    });
            }
            None => return,
        }
        self.queue_draw();
    }

    // Convert once at pen-down. Use logical pixels for the catch distance
    // and document coordinates for the line, regardless of scale or zoom.
    pub(crate) fn guide(&self, canvas: &RnCanvas, pos: V) -> Option<(V, V)> {
        if !self.is_mapped() {
            return None;
        }
        let transform = canvas.engine_ref().camera.transform();
        let screen = transform * na::Point2::from(pos);
        let point = canvas.compute_point(
            self,
            &graphene::Point::new(screen.x as f32, screen.y as f32),
        )?;
        let p = self.local(V::new(f64::from(point.x()), f64::from(point.y())));
        if p.x.abs() > self.half() + TOLERANCE || (p.y.abs() - EDGE).abs() > TOLERANCE {
            return None;
        }
        let rot = na::Rotation2::new(self.imp().angle.get());
        let engine = canvas.engine_ref();
        let width = canvas
            .root()
            .and_downcast::<crate::RnAppWindow>()?
            .engine_config()
            .read()
            .pens_config
            .brush_config
            .stroke_width();
        // Clear the 1.5 px outline plus half the actual stroke on either edge.
        let outer = EDGE + 1.5 + 0.5 * width * engine.camera.total_zoom();
        let delta = rot * V::new(0., outer.copysign(p.y) - p.y);
        let inverse = transform.inverse();
        let anchor = (inverse * (screen + delta)).coords;
        let axis = (inverse * (rot * V::x())).normalize();
        Some((anchor, axis))
    }

    fn paint(&self, cr: &cairo::Context) -> Result<(), cairo::Error> {
        let c = self.center();
        let a = self.imp().angle.get();
        let h = self.half();
        cr.translate(c.x, c.y);
        cr.rotate(a);
        cr.rectangle(-h, -EDGE, h * 2., EDGE * 2.);
        cr.set_source_rgba(0.69, 0.89, 0.96, 0.78);
        cr.fill_preserve()?;
        cr.set_source_rgba(0.03, 0.27, 0.41, 0.9);
        cr.set_line_width(1.5);
        cr.stroke()?;
        cr.set_line_width(1.);
        let mm = self.mm();
        let grips = [self.grip(-1.), self.grip(1.)];
        if mm > 0. {
            // Omit minor ticks when they would merge. All coordinates are
            // integer metric multiples, including at fractional zoom.
            let step = [1, 5, 10, 50, 100, 500, 1000]
                .into_iter()
                .find(|&n| f64::from(n) * mm >= 2.7)
                .unwrap_or(1000);
            let labels = [10, 20, 50, 100, 200, 500, 1000]
                .into_iter()
                .find(|&n| f64::from(n) * mm >= 29.)
                .unwrap_or(1000);
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
            cr.set_font_size(11.);
            let max = ((2. * h - 16.) / mm).floor() as i32;
            for i in (0..=max).step_by(step as usize) {
                let x = -h + 8. + f64::from(i) * mm;
                let len = if i % 10 == 0 {
                    14.
                } else if i % 5 == 0 {
                    10.
                } else {
                    5.
                };
                for side in [-1., 1.] {
                    cr.move_to(x, EDGE * side);
                    cr.line_to(x, (EDGE - len) * side);
                }
                if i % labels == 0 && grips.iter().all(|g| (g - x).abs() > 21.) {
                    let text = if i == 0 {
                        "0".to_string()
                    } else {
                        (i / 10).to_string()
                    };
                    let half = cr.text_extents(&text)?.x_advance() / 2.;
                    if x + half < h {
                        cr.move_to(x - half, -13.);
                        cr.show_text(&text)?;
                    }
                }
            }
            cr.stroke()?;
            cr.move_to(-8., 20.);
            cr.show_text("cm")?;
        }
        for x in grips {
            cr.arc(x, 0., 17., 0., TAU);
            cr.set_source_rgb(0.06, 0.30, 0.45);
            cr.fill()?;
            cr.set_source_rgb(1., 1., 1.);
            cr.arc(x, 0., 8., -1.6, 2.7);
            cr.set_line_width(2.);
            cr.stroke()?;
            cr.move_to(x - 1., -12.);
            cr.line_to(x - 5., -8.);
            cr.line_to(x - 1., -4.);
            cr.stroke()?;
        }
        cr.set_source_rgb(0.04, 0.22, 0.34);
        let deg = (a.to_degrees() + 90.).rem_euclid(180.) - 90.;
        let label = format!(
            "{:.0}°",
            if deg.abs() >= 89.5 {
                90.
            } else {
                deg.round() + 0.
            }
        );
        if a.cos() < 0. {
            cr.rotate(TAU * 0.5);
        }
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(15.);
        cr.move_to(-cr.text_extents(&label)?.x_advance() / 2., 5.);
        cr.show_text(&label)?;
        for x in [-42., 42.] {
            for dx in [-3., 3.] {
                for dy in [-6., 0., 6.] {
                    cr.arc(x + dx, dy, 1.7, 0., TAU);
                    cr.fill()?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn prepare_stroke(canvas: &RnCanvas, pos: V) {
    if canvas.engine_ref().penholder.current_pen_progress()
        == rnote_compose::penevent::PenProgress::InProgress
    {
        return;
    }
    if let Some(window) = canvas.root().and_downcast::<crate::RnAppWindow>() {
        let guide = window.overlays().ruler().guide(canvas, pos);
        if let rnote_engine::pens::Pen::Brush(brush) =
            canvas.engine_mut().penholder.current_pen_mut()
        {
            brush.set_ruler_guide(guide);
        }
    }
}

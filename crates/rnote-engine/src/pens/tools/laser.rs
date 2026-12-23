// Laser ink is an overlay owned by one open document. It never enters the
// stroke store, the undo history or a saved/exported document.
use crate::engine::EngineView;
use crate::{DrawableOnDoc, WidgetFlags};
use p2d::bounding_volume::{Aabb, BoundingVolume};
use piet::RenderContext;
use rnote_compose::PenPath;
use rnote_compose::color;
use rnote_compose::eventresult::{EventPropagation, EventResult};
use rnote_compose::ext::AabbExt;
use rnote_compose::penevent::{PenEvent, PenProgress};
use rnote_compose::penpath::Segment;
use rnote_compose::shapes::Shapeable;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub struct LaserTool {
    locked: Vec<Vec<PenPath>>,
    pending: Vec<PenPath>,
    deadline: Option<Instant>,
    changed: bool,
}

impl LaserTool {
    pub const DEFAULT_DELAY: Duration = Duration::from_millis(1500);
    const FADE: Duration = Duration::from_millis(250);
    fn opacity(&self, now: Instant) -> f64 {
        let Some(deadline) = self.deadline else {
            return 1.;
        };
        let t = (deadline.saturating_duration_since(now).as_secs_f64() / Self::FADE.as_secs_f64())
            .min(1.);
        t * t * (3. - 2. * t)
    }
    const STYLE: piet::StrokeStyle = piet::StrokeStyle::new()
        .line_join(piet::LineJoin::Round)
        .line_cap(piet::LineCap::Round);

    pub fn locked_count(&self) -> usize {
        self.locked.len()
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn drawing(&self) -> bool {
        self.has_pending() && self.deadline.is_none()
    }

    fn expire(&mut self, now: Instant) {
        if self.deadline.is_some_and(|end| now >= end) {
            self.pending.clear();
            self.deadline = None;
            self.changed = true;
        }
    }

    // Use the existing canvas clock. Static laser ink needs no frame-by-frame
    // repaint. A hidden tab also checks the deadline when it becomes visible.
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        self.expire(now);
        std::mem::take(&mut self.changed) || self.opacity(now) < 1.
    }

    pub fn lock(&mut self, now: Instant) {
        self.expire(now);
        if self.deadline.take().is_some() {
            self.locked.push(std::mem::take(&mut self.pending));
            self.changed = true;
        }
    }

    pub fn unlock(&mut self, group: Option<usize>) {
        match group {
            Some(i) if i < self.locked.len() => {
                self.locked.remove(i);
            }
            Some(_) => return,
            None => self.locked.clear(),
        }
        self.changed = true;
    }

    pub(crate) fn release(&mut self, now: Instant, delay: Duration) {
        if self.drawing() {
            self.deadline = Some(now + delay);
            self.changed = true;
        }
    }

    pub(super) fn handle_event(
        &mut self,
        event: PenEvent,
        now: Instant,
        delay: Duration,
    ) -> (EventResult<PenProgress>, WidgetFlags) {
        self.expire(now);
        let progress = match event {
            PenEvent::Down { element, .. } if element.pos.iter().all(|v| v.is_finite()) => {
                if self.drawing() {
                    let path = self.pending.last_mut().unwrap();
                    let prev = path.segments.last().map(Segment::end).unwrap_or(path.start);
                    if element.pos != prev.pos {
                        path.segments.push(Segment::LineTo { end: element });
                    }
                } else {
                    // A second pen-down before expiry continues this group, but
                    // starts a separate line and cancels its old deadline.
                    self.pending.push(PenPath::new(element));
                    self.deadline = None;
                    self.changed = true;
                }
                PenProgress::InProgress
            }
            PenEvent::Up { .. } | PenEvent::Cancel | PenEvent::Proximity { .. }
                if self.drawing() =>
            {
                self.release(now, delay);
                PenProgress::Finished
            }
            _ => {
                return (
                    EventResult {
                        handled: false,
                        propagate: EventPropagation::Proceed,
                        progress: if self.drawing() {
                            PenProgress::InProgress
                        } else {
                            PenProgress::Idle
                        },
                    },
                    WidgetFlags::default(),
                );
            }
        };
        (
            EventResult {
                handled: true,
                propagate: EventPropagation::Stop,
                progress,
            },
            WidgetFlags::default(),
        )
    }

    fn paths(&self) -> impl Iterator<Item = &PenPath> {
        self.locked.iter().flatten().chain(&self.pending)
    }
}

impl DrawableOnDoc for LaserTool {
    fn bounds_on_doc(&self, engine_view: &EngineView) -> Option<Aabb> {
        self.paths()
            .map(|p| p.bounds())
            .reduce(|a, b| a.merged(&b))
            .map(|b| b.extend_by(na::Vector2::repeat(8. / engine_view.camera.total_zoom())))
    }

    fn draw_on_doc(
        &self,
        cx: &mut piet_cairo::CairoRenderContext,
        engine_view: &EngineView,
    ) -> anyhow::Result<()> {
        let scale = 1. / engine_view.camera.total_zoom();
        let alpha = self.opacity(Instant::now());
        let locked = self.locked.iter().flatten().map(|p| (p, 1.));
        for (path, opacity) in locked.chain(self.pending.iter().map(|p| (p, alpha))) {
            let line = path.outline_path();
            for (width, color) in [(6., color::GNOME_REDS[1]), (1.4, color::GNOME_BRIGHTS[1])] {
                let color = color.with_alpha(opacity);
                if path.segments.is_empty() {
                    cx.fill(
                        kurbo::Circle::new(
                            (path.start.pos.x, path.start.pos.y),
                            width * 0.5 * scale,
                        ),
                        &color,
                    );
                } else {
                    cx.stroke_styled(&line, &color, width * scale, &Self::STYLE);
                }
            }
        }
        if self.drawing() {
            let path = self.pending.last().unwrap();
            let pos = path
                .segments
                .last()
                .map(Segment::end)
                .unwrap_or(path.start)
                .pos;
            for (radius, color) in [(5., color::GNOME_REDS[1]), (2.5, color::GNOME_BRIGHTS[1])] {
                cx.fill(kurbo::Circle::new((pos.x, pos.y), radius * scale), &color);
            }
        }
        Ok(())
    }
}

// Imports
use super::PenBehaviour;
use super::PenStyle;
use super::held_shape::{Fit, Trace};
use super::pensconfig::brushconfig::BrushStyle;
use crate::engine::{EngineView, EngineViewMut};
use crate::store::StrokeKey;
use crate::store::chrono_comp::StrokeLayer;
use crate::strokes::BrushStroke;
use crate::strokes::ShapeStroke;
use crate::strokes::Stroke;
use crate::{DrawableOnDoc, WidgetFlags};
use p2d::bounding_volume::{Aabb, BoundingVolume};
use piet::RenderContext;
use rnote_compose::Constraints;
use rnote_compose::Style;
use rnote_compose::builders::buildable::{Buildable, BuilderCreator, BuilderProgress};
use rnote_compose::builders::{
    PenPathBuilderType, PenPathCurvedBuilder, PenPathModeledBuilder, PenPathSimpleBuilder,
};
use rnote_compose::eventresult::{EventPropagation, EventResult};
use rnote_compose::penevent::{PenEvent, PenProgress};
use rnote_compose::penpath::{Element, Segment};
use rnote_compose::style::Composer;
use std::time::Instant;

#[derive(Debug)]
enum BrushState {
    Idle,
    Drawing {
        path_builder: Box<dyn Buildable<Emit = Segment>>,
        current_stroke_key: StrokeKey,
        preview_style: Style,
        trace: Trace,
    },
    Snapped {
        fit: Fit,
        pointer: na::Vector2<f64>,
        style: Style,
        layer: StrokeLayer,
    },
}

#[derive(Debug)]
pub struct Brush {
    state: BrushState,
    guide: Option<(na::Vector2<f64>, na::Vector2<f64>)>,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            state: BrushState::Idle,
            guide: None,
        }
    }
}

impl PenBehaviour for Brush {
    fn init(&mut self, _engine_view: &EngineView) -> WidgetFlags {
        WidgetFlags::default()
    }

    fn deinit(&mut self) -> WidgetFlags {
        WidgetFlags::default()
    }

    fn style(&self) -> PenStyle {
        PenStyle::Brush
    }

    fn update_state(&mut self, _engine_view: &mut EngineViewMut) -> WidgetFlags {
        WidgetFlags::default()
    }

    fn handle_animation_frame(&mut self, view: &mut EngineViewMut) {
        let BrushState::Drawing {
            trace,
            current_stroke_key,
            ..
        } = &mut self.state
        else {
            return;
        };
        let Some(fit) = trace.poll(Instant::now(), view.camera.total_zoom()) else {
            if trace.waiting() {
                view.animation.claim_frame();
            }
            return;
        };
        // The freehand stroke is still provisional and has no undo entry.
        // Use Rnote's vector preview until release, like the native shape tool.
        if !matches!(
            view.store.get_stroke_ref(*current_stroke_key),
            Some(Stroke::BrushStroke(_))
        ) {
            return;
        }
        view.store.remove_stroke(*current_stroke_key);
        let brush = &view.config.pens_config.brush_config;
        let source = brush.style_for_current_options();
        let mut style = Style::default();
        style.set_stroke_width(source.stroke_width());
        if let Some(color) = source.stroke_color() {
            style.set_stroke_color(color);
        }
        self.state = BrushState::Snapped {
            pointer: fit.initial_pointer(),
            fit,
            style,
            layer: brush.layer_for_current_options(),
        };
    }

    fn handle_event(
        &mut self,
        mut event: PenEvent,
        now: Instant,
        engine_view: &mut EngineViewMut,
    ) -> (EventResult<PenProgress>, WidgetFlags) {
        let mut widget_flags = WidgetFlags::default();

        if let Some((origin, axis)) = self.guide
            && let PenEvent::Down { element, .. } | PenEvent::Up { element, .. } = &mut event
        {
            element.pos = origin + axis * (element.pos - origin).dot(&axis);
        }
        let event_result = match (&mut self.state, event) {
            (BrushState::Idle, PenEvent::Down { element, .. }) => {
                if element.pos.iter().all(|v| v.is_finite())
                    && (engine_view.document.config.layout.writable_margin()
                        || !element.filter_by_bounds(engine_view.document.bounds().loosened(30.)))
                {
                    #[cfg(feature = "ui")]
                    {
                        if engine_view.config.pens_config.brush_config.style == BrushStyle::Marker {
                            play_marker_sound(engine_view);
                        } else {
                            trigger_brush_sound(engine_view);
                        }
                    }

                    engine_view
                        .config
                        .pens_config
                        .brush_config
                        .new_style_seeds();

                    let preview_style = Self::get_preview_style(&engine_view.as_im());
                    let brushstroke =
                        Stroke::BrushStroke(BrushStroke::new(element, preview_style.clone()));

                    let current_stroke_key = engine_view.store.insert_stroke(
                        brushstroke,
                        Some(
                            engine_view
                                .config
                                .pens_config
                                .brush_config
                                .layer_for_current_options(),
                        ),
                    );

                    engine_view.store.regenerate_rendering_for_stroke(
                        current_stroke_key,
                        engine_view.camera.viewport(),
                        engine_view.camera.image_scale(),
                    );

                    self.state = BrushState::Drawing {
                        trace: Trace::new(element.pos, now),
                        path_builder: new_builder(
                            if self.guide.is_some() {
                                PenPathBuilderType::Simple
                            } else {
                                engine_view.config.pens_config.brush_config.builder_type
                            },
                            element,
                            now,
                        ),
                        current_stroke_key,
                        preview_style,
                    };

                    EventResult {
                        handled: true,
                        propagate: EventPropagation::Stop,
                        progress: PenProgress::InProgress,
                    }
                } else {
                    EventResult {
                        handled: false,
                        propagate: EventPropagation::Proceed,
                        progress: PenProgress::Idle,
                    }
                }
            }
            (BrushState::Idle, _) => EventResult {
                handled: false,
                propagate: EventPropagation::Proceed,
                progress: PenProgress::Idle,
            },
            (
                BrushState::Snapped {
                    fit,
                    pointer,
                    style,
                    layer,
                },
                event,
            ) => {
                let mut progress = PenProgress::InProgress;
                match event {
                    PenEvent::Down { element, .. } => {
                        if element.pos.iter().all(|v| v.is_finite()) {
                            *pointer = element.pos;
                        }
                    }
                    PenEvent::Up { .. } | PenEvent::Cancel | PenEvent::Proximity { .. } => {
                        let shape =
                            fit.shape(*pointer, !engine_view.config.disable_held_shape_snap);
                        let stroke = Stroke::ShapeStroke(ShapeStroke::new(shape, style.clone()));
                        let key = engine_view.store.insert_stroke(stroke, Some(*layer));
                        engine_view.store.regenerate_rendering_for_stroke(
                            key,
                            engine_view.camera.viewport(),
                            engine_view.camera.image_scale(),
                        );
                        widget_flags |= engine_view
                            .document
                            .resize_autoexpand(engine_view.store, engine_view.camera)
                            | engine_view.store.record(now);
                        widget_flags.store_modified = true;
                        self.state = BrushState::Idle;
                        progress = PenProgress::Finished;
                    }
                    _ => {}
                }
                EventResult {
                    handled: true,
                    propagate: EventPropagation::Stop,
                    progress,
                }
            }
            (
                BrushState::Drawing {
                    current_stroke_key, ..
                },
                PenEvent::Cancel,
            ) => {
                if let Some(Stroke::BrushStroke(brushstroke)) =
                    engine_view.store.get_stroke_mut(*current_stroke_key)
                {
                    brushstroke.style = engine_view
                        .config
                        .pens_config
                        .brush_config
                        .style_for_current_options();
                }

                // Finish up the last stroke
                engine_view
                    .store
                    .update_geometry_for_stroke(*current_stroke_key);
                engine_view.store.regenerate_rendering_for_stroke_threaded(
                    engine_view.tasks_tx.clone(),
                    *current_stroke_key,
                    engine_view.camera.viewport(),
                    engine_view.camera.image_scale(),
                );
                widget_flags |= engine_view
                    .document
                    .resize_autoexpand(engine_view.store, engine_view.camera);

                self.state = BrushState::Idle;

                widget_flags |= engine_view.store.record(Instant::now());
                widget_flags.store_modified = true;

                EventResult {
                    handled: true,
                    propagate: EventPropagation::Stop,
                    progress: PenProgress::Finished,
                }
            }
            (
                BrushState::Drawing {
                    path_builder,
                    current_stroke_key,
                    trace,
                    ..
                },
                pen_event,
            ) => {
                if let PenEvent::Down { element, .. } = &pen_event
                    && self.guide.is_none()
                    && trace.push(element.pos, now, engine_view.camera.total_zoom())
                    && !engine_view.animation.frame_in_flight()
                {
                    engine_view.animation.claim_frame();
                }
                let builder_result =
                    path_builder.handle_event(pen_event, now, Constraints::default());
                let handled = builder_result.handled;
                let propagate = builder_result.propagate;

                let progress = match builder_result.progress {
                    BuilderProgress::InProgress => {
                        #[cfg(feature = "ui")]
                        {
                            if engine_view.config.pens_config.brush_config.style
                                != BrushStyle::Marker
                            {
                                trigger_brush_sound(engine_view);
                            }
                        }

                        PenProgress::InProgress
                    }
                    BuilderProgress::EmitContinue(segments) => {
                        #[cfg(feature = "ui")]
                        {
                            if engine_view.config.pens_config.brush_config.style
                                != BrushStyle::Marker
                            {
                                trigger_brush_sound(engine_view);
                            }
                        }

                        let n_segments = segments.len();

                        if n_segments != 0 {
                            if let Some(Stroke::BrushStroke(brushstroke)) =
                                engine_view.store.get_stroke_mut(*current_stroke_key)
                            {
                                brushstroke.extend_w_segments(segments);
                                widget_flags.store_modified = true;
                            }

                            engine_view.store.append_rendering_last_segments(
                                engine_view.tasks_tx.clone(),
                                *current_stroke_key,
                                n_segments,
                                engine_view.camera.viewport(),
                                engine_view.camera.image_scale(),
                            );
                        }

                        PenProgress::InProgress
                    }
                    BuilderProgress::Finished(segments) => {
                        let n_segments = segments.len();

                        if n_segments != 0 {
                            if let Some(Stroke::BrushStroke(brushstroke)) =
                                engine_view.store.get_stroke_mut(*current_stroke_key)
                            {
                                brushstroke.extend_w_segments(segments);
                                widget_flags.store_modified = true;
                            }

                            engine_view.store.append_rendering_last_segments(
                                engine_view.tasks_tx.clone(),
                                *current_stroke_key,
                                n_segments,
                                engine_view.camera.viewport(),
                                engine_view.camera.image_scale(),
                            );
                        }

                        if let Some(Stroke::BrushStroke(brushstroke)) =
                            engine_view.store.get_stroke_mut(*current_stroke_key)
                        {
                            brushstroke.style = engine_view
                                .config
                                .pens_config
                                .brush_config
                                .style_for_current_options();
                        }

                        // Finish up the last stroke
                        engine_view
                            .store
                            .update_geometry_for_stroke(*current_stroke_key);
                        engine_view.store.regenerate_rendering_for_stroke_threaded(
                            engine_view.tasks_tx.clone(),
                            *current_stroke_key,
                            engine_view.camera.viewport(),
                            engine_view.camera.image_scale(),
                        );
                        widget_flags |= engine_view
                            .document
                            .resize_autoexpand(engine_view.store, engine_view.camera);

                        self.state = BrushState::Idle;

                        widget_flags |= engine_view.store.record(Instant::now());
                        widget_flags.store_modified = true;

                        PenProgress::Finished
                    }
                };

                EventResult {
                    handled,
                    propagate,
                    progress,
                }
            }
        };

        if matches!(self.state, BrushState::Idle) {
            self.guide = None;
        }
        (event_result, widget_flags)
    }
}

impl DrawableOnDoc for Brush {
    fn bounds_on_doc(&self, engine_view: &EngineView) -> Option<Aabb> {
        let style = engine_view
            .config
            .pens_config
            .brush_config
            .style_for_current_options();

        match &self.state {
            BrushState::Idle => None,
            BrushState::Snapped {
                fit,
                pointer,
                style,
                ..
            } => {
                let mut bounds = fit
                    .shape(*pointer, !engine_view.config.disable_held_shape_snap)
                    .composed_bounds(style);
                // The raw tip can be outside the straightened line.
                bounds.take_point((*pointer).into());
                Some(bounds.loosened(10. / engine_view.camera.total_zoom()))
            }
            BrushState::Drawing { path_builder, .. } => {
                path_builder.bounds(&style, engine_view.camera.zoom())
            }
        }
    }

    fn draw_on_doc(
        &self,
        cx: &mut piet_cairo::CairoRenderContext,
        engine_view: &EngineView,
    ) -> anyhow::Result<()> {
        cx.save().map_err(|e| anyhow::anyhow!("{e:?}"))?;

        match &self.state {
            BrushState::Idle => {}
            BrushState::Snapped {
                fit,
                pointer,
                style,
                ..
            } => {
                fit.shape(*pointer, !engine_view.config.disable_held_shape_snap)
                    .draw_composed(cx, style);
                let scale = 1. / engine_view.camera.total_zoom();
                let ring = kurbo::Circle::new((pointer.x, pointer.y), 5. * scale);
                cx.stroke(ring, &piet::Color::WHITE, 3. * scale);
                cx.stroke(ring, &piet::Color::rgb8(28, 113, 216), 1.5 * scale);
            }
            BrushState::Drawing {
                path_builder,
                preview_style,
                ..
            } => {
                match engine_view.config.pens_config.brush_config.style {
                    BrushStyle::Marker => {
                        // The translucent marker is already rendered in the store.
                    }
                    BrushStyle::Solid | BrushStyle::Textured => {
                        path_builder.draw_styled(
                            cx,
                            preview_style,
                            engine_view.camera.total_zoom(),
                        );
                    }
                }
            }
        }

        cx.restore().map_err(|e| anyhow::anyhow!("{e:?}"))?;
        Ok(())
    }
}

impl Brush {
    // Anchor a stroke only at pen-down. Crossing the ruler later must
    // neither hijack a free stroke nor release a guided one.
    pub fn set_ruler_guide(&mut self, guide: Option<(na::Vector2<f64>, na::Vector2<f64>)>) {
        if matches!(self.state, BrushState::Idle) {
            self.guide = guide;
        }
    }

    fn get_preview_style(engine_view: &EngineView) -> Style {
        let mut style = engine_view
            .config
            .pens_config
            .brush_config
            .style_for_current_options();

        if engine_view.config.pens_config.brush_config.style != BrushStyle::Marker
            && let Some(mut stroke_color) = style.stroke_color()
        {
            stroke_color.a = 1.0;
            style.set_stroke_color(stroke_color);
        }

        style
    }
}

#[cfg(feature = "ui")]
fn play_marker_sound(engine_view: &mut EngineViewMut) {
    if let Some(audioplayer) = engine_view.audioplayer {
        audioplayer.play_random_marker_sound();
    }
}

#[cfg(feature = "ui")]
fn trigger_brush_sound(engine_view: &mut EngineViewMut) {
    if let Some(audioplayer) = engine_view.audioplayer.as_mut() {
        audioplayer.trigger_random_brush_sound();
    }
}

fn new_builder(
    builder_type: PenPathBuilderType,
    element: Element,
    now: Instant,
) -> Box<dyn Buildable<Emit = Segment>> {
    match builder_type {
        PenPathBuilderType::Simple => Box::new(PenPathSimpleBuilder::start(element, now)),
        PenPathBuilderType::Curved => Box::new(PenPathCurvedBuilder::start(element, now)),
        PenPathBuilderType::Modeled => Box::new(PenPathModeledBuilder::start(element, now)),
    }
}

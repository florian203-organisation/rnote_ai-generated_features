// Only take a single touch or primary mouse press that starts on a handle.
// Let pinch zoom see the contact first, ahead of the scroller and ink.
use super::RnCanvas;
use gtk4::{
    EventControllerLegacy, GestureZoom, Native, PropagationPhase, ScrolledWindow, gdk, glib,
    glib::clone, graphene, prelude::*,
};
use rnote_engine::ext::GraphenePointExt;
use std::{cell::RefCell, rc::Rc};

fn doc_point(event: &gdk::Event, canvas: &RnCanvas) -> Option<na::Vector2<f64>> {
    let native = Native::for_surface(&event.surface()?)?;
    let (tx, ty) = native.surface_transform();
    let (x, y) = event.position()?;
    let p = native.compute_point(
        canvas,
        &graphene::Point::new((x - tx) as f32, (y - ty) as f32),
    )?;
    let pos = p.to_na_vec();
    if pos.x < 0. || pos.y < 0. || pos.x > canvas.width() as f64 || pos.y > canvas.height() as f64 {
        return None;
    }
    Some((canvas.engine_ref().camera.transform().inverse() * na::Point2::from(pos)).coords)
}

fn cancel(canvas: &RnCanvas) {
    if canvas.engine_mut().cancel_node_drag() {
        canvas.queue_draw();
    }
}

fn direct_touch(
    kind: gdk::EventType,
    source: gdk::InputSource,
    has_tool: bool,
    emulated: bool,
) -> Option<bool> {
    use gdk::{EventType as E, InputSource as S};
    if has_tool {
        return None;
    }
    match (kind, source) {
        (E::TouchBegin, S::Touchscreen) => Some(true),
        (E::ButtonPress, S::Mouse | S::Touchpad | S::Trackpoint) if !emulated => Some(false),
        _ => None,
    }
}

enum Contact {
    Mouse,
    Touch(gdk::EventSequence),
}

pub(crate) fn setup(scroller: &ScrolledWindow, canvas: &RnCanvas, zoom: &GestureZoom) {
    use gdk::EventType as E;
    use glib::Propagation::{Proceed, Stop};
    let controller = EventControllerLegacy::builder()
        .name("geometry_point_drag")
        .propagation_phase(PropagationPhase::Capture)
        .build();
    let active = Rc::new(RefCell::new(None::<Contact>));
    canvas.connect_unmap(clone!(
        #[strong]
        active,
        move |canvas| {
            if active.take().is_some() {
                cancel(canvas);
            }
        }
    ));
    zoom.connect_begin(clone!(
        #[weak]
        canvas,
        #[strong]
        active,
        move |_, _| {
            if active.take().is_some() {
                cancel(&canvas);
            }
        }
    ));
    controller.connect_event(clone!(
        #[weak]
        canvas,
        #[upgrade_or]
        Proceed,
        move |_, event| {
            let kind = event.event_type();
            let Some(device) = event.device() else {
                return Proceed;
            };
            // No tablet event (including releases or hover) may move a grip.
            if event.device_tool().is_some()
                || matches!(
                    device.source(),
                    gdk::InputSource::Pen | gdk::InputSource::TabletPad
                )
            {
                if kind == E::ButtonPress && active.take().is_some() {
                    cancel(&canvas);
                }
                return Proceed;
            }
            if matches!(kind, E::ButtonPress | E::ButtonRelease)
                && !event
                    .downcast_ref::<gdk::ButtonEvent>()
                    .is_some_and(|e| e.button() == gdk::BUTTON_PRIMARY)
            {
                return Proceed;
            }
            if let Some(touch) = direct_touch(
                kind,
                device.source(),
                event.device_tool().is_some(),
                event.is_pointer_emulated(),
            ) {
                if active.take().is_some() {
                    cancel(&canvas);
                    return Proceed;
                }
                if event.modifier_state().intersects(
                    gdk::ModifierType::ALT_MASK
                        | gdk::ModifierType::CONTROL_MASK
                        | gdk::ModifierType::SHIFT_MASK,
                ) {
                    return Proceed;
                }
                let Some(pos) = doc_point(event, &canvas) else {
                    return Proceed;
                };
                if !canvas.engine_mut().begin_node_drag(pos, touch) {
                    return Proceed;
                }
                active.replace(Some(if touch {
                    Contact::Touch(event.event_sequence())
                } else {
                    Contact::Mouse
                }));
                canvas.grab_focus();
                canvas.queue_draw();
                return Stop;
            }
            let ours = match (&*active.borrow(), kind) {
                (Some(Contact::Mouse), E::MotionNotify | E::ButtonRelease) => {
                    !event.is_pointer_emulated()
                }
                (Some(Contact::Touch(seq)), E::TouchUpdate | E::TouchEnd | E::TouchCancel) => {
                    *seq == event.event_sequence()
                }
                _ => false,
            };
            if !ours {
                return Proceed;
            }
            match kind {
                E::ButtonRelease | E::TouchEnd => {
                    active.take();
                    if let Some(pos) = doc_point(event, &canvas) {
                        let flags = canvas.engine_mut().end_node_drag(pos);
                        canvas.emit_handle_widget_flags(flags);
                    } else {
                        cancel(&canvas);
                    }
                }
                E::TouchCancel => {
                    active.take();
                    cancel(&canvas);
                }
                _ => {
                    if let Some(pos) = doc_point(event, &canvas)
                        && canvas.engine_mut().update_node_drag(pos)
                    {
                        canvas.queue_draw();
                    }
                }
            }
            Stop
        }
    ));
    scroller.add_controller(controller);
}

#[cfg(test)]
#[test]
fn only_fingers_and_primary_pointers_edit_nodes() {
    use gdk::{EventType as E, InputSource as S};
    assert_eq!(
        direct_touch(E::TouchBegin, S::Touchscreen, false, true),
        Some(true)
    );
    assert_eq!(
        direct_touch(E::ButtonPress, S::Mouse, false, false),
        Some(false)
    );
    assert_eq!(direct_touch(E::ButtonPress, S::Mouse, true, false), None);
    assert_eq!(direct_touch(E::ButtonPress, S::Mouse, false, true), None);
    assert_eq!(direct_touch(E::ButtonPress, S::Pen, false, false), None);
    assert_eq!(direct_touch(E::ButtonPress, S::Pen, true, false), None);
}

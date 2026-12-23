use crate::{RnAppWindow, RnCanvas};
use adw::prelude::*;
use gtk4::{DrawingArea, DropDown, Orientation, Scale, SpinButton, glib, glib::clone};
use rnote_engine::pens::pensconfig::BrushConfig;

const MIN: f64 = BrushConfig::STROKE_WIDTH_MIN;
const MAX: f64 = BrushConfig::STROKE_WIDTH_MAX;

// Keep the left half of the slider useful for fine handwriting.
fn slider_position(value: f64, relative: bool) -> f64 {
    if relative {
        (value / 100.).log10()
    } else if value < 5. {
        (value / 5.).log(5. / MIN)
    } else {
        (value / 5.).log(MAX / 5.)
    }
}

fn configure(spin: &SpinButton, relative: bool, initial: f64) {
    if relative {
        spin.set_range(10., 1000.);
        spin.set_digits(0);
        spin.set_increments(5., 25.);
        spin.set_value(100.);
    } else {
        spin.set_range(MIN, MAX);
        spin.set_digits(2);
        spin.set_increments(0.1, 1.);
        spin.set_value(initial);
    }
}

pub(crate) async fn choose(window: &RnAppWindow, canvas: &RnCanvas, (lo, hi): (f64, f64)) {
    let mixed = (hi - lo).abs() > 0.00001;
    let initial = lo.clamp(MIN, MAX);
    let dialog = adw::AlertDialog::builder()
        .heading("Strichstärke ändern")
        .body(if mixed {
            "Mit Prozent bleiben die Unterschiede zwischen dünnen und dicken Strichen erhalten."
        } else {
            "Die Position und Größe der Handschrift bleiben erhalten."
        })
        .build();
    dialog.add_responses(&[("cancel", "Abbrechen"), ("apply", "Übernehmen")]);
    dialog.set_default_response(Some("apply"));
    dialog.set_close_response("cancel");
    dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);

    let panel = gtk4::Box::new(Orientation::Vertical, 10);
    let row = gtk4::Box::new(Orientation::Horizontal, 10);
    let mode = DropDown::from_strings(&["Feste Stärke", "Prozent (%)"]);
    mode.set_selected(u32::from(mixed));
    mode.set_hexpand(true);
    let spin = SpinButton::with_range(MIN, MAX, 0.1);
    spin.set_numeric(true);
    spin.set_width_chars(6);
    configure(&spin, mixed, initial);
    let scale = Scale::with_range(Orientation::Horizontal, -1., 1., 0.005);
    scale.set_draw_value(false);
    scale.set_value(slider_position(spin.value(), mixed));
    let preview = DrawingArea::builder().content_height(60).build();
    row.append(&mode);
    row.append(&spin);
    panel.append(&row);
    panel.append(&scale);
    panel.append(&preview);
    dialog.set_extra_child(Some(&panel));

    // Two samples at the same scale. Only the dialog preview changes before Apply.
    preview.set_draw_func(clone!(
        #[weak]
        spin,
        #[weak]
        mode,
        move |area, cr, w, h| {
            let new = if mode.selected() == 1 {
                initial * spin.value() / 100.
            } else {
                spin.value()
            };
            let new = new.clamp(MIN, MAX);
            let ink = area.color();
            let magnify = (24. / initial.max(new)).min(2.);
            cr.set_line_cap(gtk4::cairo::LineCap::Round);
            let half = w as f64 / 2.;
            let y = h as f64 / 2.;
            for (offset, width, opacity) in [(0., initial, 0.45), (half, new, 1.)] {
                cr.set_source_rgba(
                    ink.red() as f64,
                    ink.green() as f64,
                    ink.blue() as f64,
                    opacity,
                );
                cr.set_line_width((width * magnify).max(0.3));
                cr.move_to(offset + 16., y);
                cr.curve_to(
                    offset + half * 0.40,
                    y - 42.,
                    offset + half * 0.60,
                    y + 42.,
                    offset + half - 16.,
                    y,
                );
                let _ = cr.stroke();
            }
        }
    ));
    // Avoid re-quantizing values entered in the spin button.
    let syncing = std::rc::Rc::new(std::cell::Cell::new(false));
    scale.connect_value_changed(clone!(
        #[weak]
        spin,
        #[weak]
        mode,
        #[strong]
        syncing,
        move |scale| {
            if syncing.get() {
                return;
            }
            syncing.set(true);
            let x = scale.value();
            let v = if mode.selected() == 1 {
                (100. * 10_f64.powf(x)).round()
            } else {
                let base = if x < 0. { 5. / MIN } else { MAX / 5. };
                (500. * base.powf(x)).round() / 100.
            };
            spin.set_value(v);
            syncing.set(false);
        }
    ));
    spin.connect_value_changed(clone!(
        #[weak]
        scale,
        #[weak]
        mode,
        #[weak]
        preview,
        #[strong]
        syncing,
        move |spin| {
            preview.queue_draw();
            if syncing.get() {
                return;
            }
            syncing.set(true);
            scale.set_value(slider_position(spin.value(), mode.selected() == 1));
            syncing.set(false);
        }
    ));
    mode.connect_selected_notify(clone!(
        #[weak]
        scale,
        #[weak]
        spin,
        #[weak]
        preview,
        move |mode| {
            syncing.set(true);
            let relative = mode.selected() == 1;
            configure(&spin, relative, initial);
            scale.set_value(slider_position(spin.value(), relative));
            preview.queue_draw();
            syncing.set(false);
        }
    ));
    if dialog.choose_future(Some(window)).await.as_str() == "apply"
        && window.active_tab_canvas().as_ref() == Some(canvas)
    {
        spin.update();
        let flags = canvas
            .engine_mut()
            .change_selection_width(spin.value(), mode.selected() == 1);
        window.handle_widget_flags(flags, canvas);
    }
}

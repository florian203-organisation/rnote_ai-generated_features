// Local, editable Rnote selections. Each file is independent so adding or
// removing one sticker never rewrites the rest of the library.
use crate::{RnAppWindow, RnCanvas};
use gtk4::{gio, glib, glib::clone, prelude::*, subclass::prelude::ObjectSubclassIsExt};
use rnote_engine::{engine::StrokeContent, strokes::resize::ImageSizeOption};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
struct Sticker {
    name: String,
    content: StrokeContent,
}

fn library() -> anyhow::Result<PathBuf> {
    let dir = crate::penpicker::lab_file("Sticker")?;
    anyhow::ensure!(!dir.is_symlink(), "Ungültiger Stickerordner");
    Ok(dir)
}

fn load() -> anyhow::Result<Vec<(PathBuf, Sticker)>> {
    let dir = library()?;
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file()
            || path.extension().and_then(|s| s.to_str()) != Some("json")
            || !path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(glib::uuid_string_is_valid)
        {
            continue;
        }
        match std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Sticker>(&bytes).ok())
        {
            Some(sticker)
                if !sticker.content.strokes.is_empty()
                    && sticker
                        .content
                        .size()
                        .is_some_and(|s| s.iter().all(|v| v.is_finite() && *v > 0.)) =>
            {
                items.push((entry.metadata()?.modified()?, path, sticker));
            }
            _ => tracing::warn!("Ungültiger Sticker: {path:?}"),
        }
    }
    items.sort_by_key(|(time, _, _)| std::cmp::Reverse(*time));
    Ok(items
        .into_iter()
        .map(|(_, path, item)| (path, item))
        .collect())
}

fn save(canvas: &RnCanvas, name: String) -> anyhow::Result<()> {
    let content = canvas
        .engine_ref()
        .extract_selection_content()
        .ok_or_else(|| anyhow::anyhow!("Bitte zuerst etwas auswählen."))?;
    let dir = library()?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.json", glib::uuid_string_random()));
    glib::file_set_contents(path, &serde_json::to_vec(&Sticker { name, content })?)?;
    Ok(())
}

fn cancel(window: &RnAppWindow) -> bool {
    let overlays = window.overlays();
    let ui = overlays.imp();
    if ui.pending_sticker.take().is_none() {
        return false;
    }
    ui.sticker_target.set_visible(false);
    ui.sticker_hint.set_visible(false);
    if let Some(child) = ui.sticker_preview.first_child() {
        ui.sticker_preview.remove(&child);
    }
    overlays
        .penpicker()
        .imp()
        .sticker_button
        .remove_css_class("suggested-action");
    true
}

fn choose(window: &RnAppWindow, sticker: &Sticker) {
    cancel(window);
    let overlays = window.overlays();
    let ui = overlays.imp();
    ui.sticker_name.set_text(&sticker.name);
    ui.sticker_preview.append(&preview(sticker.content.clone()));
    ui.pending_sticker.replace(Some(sticker.content.clone()));
    ui.sticker_target.set_visible(true);
    ui.sticker_hint.set_visible(true);
    overlays
        .penpicker()
        .imp()
        .sticker_button
        .add_css_class("suggested-action");
}

// The placement overlay intercepts the complete pointer sequence, including
// touch even when touch drawing is off. No stroke reaches the canvas below.
pub(crate) fn place(window: &RnAppWindow, x: f64, y: f64) {
    let Some(canvas) = window.active_tab_canvas() else {
        return;
    };
    let overlays = window.overlays();
    let ui = overlays.imp();
    let Some(pt) = ui
        .sticker_target
        .compute_point(&canvas, &gtk4::graphene::Point::new(x as f32, y as f32))
    else {
        return;
    };
    let center = (canvas.engine_ref().camera.transform().inverse()
        * na::point![f64::from(pt.x()), f64::from(pt.y())])
    .coords;
    if !center.iter().all(|v| v.is_finite()) {
        return;
    }
    let Some(content) = ui.pending_sticker.borrow().clone() else {
        return;
    };
    let Some(size) = content.size() else { return };
    cancel(window);
    canvas.grab_focus();
    let mut engine = canvas.engine_mut();
    let mut flags = engine.insert_stroke_content(
        content,
        center - size * 0.5,
        ImageSizeOption::RespectOriginalSize,
    );
    flags |= engine.doc_resize_autoexpand();
    flags.store_modified = true;
    flags.refresh_ui = true;
    drop(engine);
    canvas.emit_handle_widget_flags(flags);
}

fn preview(content: StrokeContent) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::builder()
        .content_width(86)
        .content_height(52)
        .build();
    area.set_draw_func(move |_, cr, w, h| {
        let Some(bounds) = content.bounds() else {
            return;
        };
        let size = bounds.extents();
        let scale = ((f64::from(w) - 8.) / size.x).min((f64::from(h) - 8.) / size.y);
        if !scale.is_finite() || scale <= 0. {
            return;
        }
        cr.translate(f64::from(w) / 2., f64::from(h) / 2.);
        cr.scale(scale, scale);
        cr.translate(-bounds.center().x, -bounds.center().y);
        if let Err(e) = content.draw_to_cairo(cr, true, false, false, 4. / scale, scale) {
            tracing::warn!("Sticker-Vorschau: {e}");
        }
    });
    area
}

pub(crate) fn setup(button: &gtk4::MenuButton, window: &RnAppWindow) {
    let overlays = window.overlays();
    let ui = overlays.imp();
    ui.sticker_target.set_cursor_from_name(Some("crosshair"));
    let tap = gtk4::GestureClick::new();
    tap.connect_pressed(|gesture, _, _, _| {
        gesture.set_state(gtk4::EventSequenceState::Claimed);
    });
    tap.connect_released(clone!(
        #[weak]
        window,
        move |_, _, x, y| place(&window, x, y)
    ));
    ui.sticker_target.add_controller(tap);
    ui.sticker_cancel.connect_clicked(clone!(
        #[weak]
        window,
        move |_| {
            cancel(&window);
        }
    ));
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape && cancel(&window) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    window.add_controller(keys);
    ui.tabview.connect_selected_page_notify(clone!(
        #[weak]
        window,
        move |_| {
            cancel(&window);
        }
    ));
    button.connect_visible_notify(clone!(
        #[weak]
        window,
        move |b| if !b.is_visible() {
            cancel(&window);
        }
    ));
    let picker = overlays.penpicker();
    let tools = picker.imp();
    for tool in [
        &tools.brush_toggle,
        &tools.marker_toggle,
        &tools.laser_toggle,
        &tools.shaper_toggle,
        &tools.typewriter_toggle,
        &tools.eraser_toggle,
        &tools.selector_toggle,
        &tools.tools_toggle,
        &tools.ruler_toggle,
    ] {
        tool.connect_clicked(clone!(
            #[weak]
            window,
            move |_| {
                cancel(&window);
            }
        ));
    }
    let menu = gtk4::Popover::new();
    button.set_popover(Some(&menu));
    menu.connect_show(clone!(
        #[weak]
        window,
        move |menu| {
            cancel(&window);
            populate(menu, &window)
        }
    ));
    menu.connect_closed(|menu| menu.set_child(None::<&gtk4::Widget>));
}

fn populate(menu: &gtk4::Popover, window: &RnAppWindow) {
    let Some(canvas) = window.active_tab_canvas() else {
        return;
    };
    let contents = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    contents.set_width_request(294);
    let title = gtk4::Label::new(Some("Sticker"));
    title.add_css_class("heading");
    contents.append(&title);
    let items = match load() {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("Sticker: {e}");
            contents.append(&gtk4::Label::new(Some("Stickerordner nicht lesbar.")));
            menu.set_child(Some(&contents));
            return;
        }
    };
    if !canvas.engine_ref().nothing_selected() {
        let name = gtk4::Entry::builder()
            .placeholder_text("Name (optional)")
            .max_length(60)
            .build();
        let add = gtk4::Button::with_label("Auswahl als Sticker speichern");
        add.add_css_class("suggested-action");
        let mut next = items.len() + 1;
        while items
            .iter()
            .any(|(_, s)| s.name == format!("Sticker {next}"))
        {
            next += 1;
        }
        add.connect_clicked(clone!(
            #[weak]
            name,
            #[weak]
            menu,
            #[weak]
            canvas,
            #[weak]
            window,
            move |_| {
                let mut label = name.text().trim().to_string();
                if label.is_empty() {
                    label = format!("Sticker {next}");
                }
                if let Err(err) = save(&canvas, label) {
                    tracing::warn!("Sticker: {err}");
                    window
                        .overlays()
                        .dispatch_toast_error("Sticker konnte nicht gespeichert werden.");
                } else {
                    populate(&menu, &window);
                }
            }
        ));
        name.connect_activate(clone!(
            #[weak]
            add,
            move |_| add.emit_clicked()
        ));
        contents.append(&name);
        contents.append(&add);
    } else {
        let hint = gtk4::Label::new(Some(
            "Mit dem Lasso auswählen und hier als Sticker speichern.",
        ));
        hint.set_wrap(true);
        hint.set_max_width_chars(32);
        hint.set_justify(gtk4::Justification::Center);
        hint.add_css_class("dim-label");
        contents.append(&hint);
    }
    if !items.is_empty() {
        contents.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        let list = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        for (path, sticker) in items {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            let image = preview(sticker.content.clone());
            let text = gtk4::Label::new(Some(&sticker.name));
            text.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            text.set_max_width_chars(17);
            let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            body.append(&image);
            body.append(&text);
            let insert = gtk4::Button::builder()
                .hexpand(true)
                .child(&body)
                .tooltip_text(format!("{} einfügen", sticker.name))
                .build();
            insert.add_css_class("flat");
            insert.connect_clicked(clone!(
                #[weak]
                window,
                #[weak]
                menu,
                move |_| {
                    menu.popdown();
                    choose(&window, &sticker);
                }
            ));
            let remove = gtk4::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text("Sticker in den Papierkorb verschieben")
                .valign(gtk4::Align::Center)
                .build();
            remove.add_css_class("flat");
            remove.connect_clicked(clone!(
                #[weak]
                menu,
                #[weak]
                window,
                move |_| {
                    if let Err(e) = gio::File::for_path(&path).trash(gio::Cancellable::NONE) {
                        tracing::warn!("Sticker: {e}");
                        window.overlays().dispatch_toast_error(
                            "Sticker konnte nicht in den Papierkorb verschoben werden.",
                        );
                    } else {
                        populate(&menu, &window);
                    }
                }
            ));
            row.append(&insert);
            row.append(&remove);
            list.append(&row);
        }
        let scroller = gtk4::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height((window.height() / 2).clamp(100, 330))
            .build();
        contents.append(&scroller);
    }
    menu.set_child(Some(&contents));
}

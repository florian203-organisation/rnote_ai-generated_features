// One brush-width preset per swatch and brush style in the lab build.
// This file lives only beside the stand-alone test executable.
use crate::{RnAppWindow, colorpicker::RnColorSetter};
use gtk4::{glib, glib::clone, prelude::*};
use rnote_engine::pens::{
    PenStyle,
    pensconfig::{BrushConfig, brushconfig::BrushStyle},
};
use std::{cell::Cell, path::PathBuf, rc::Rc};

type Slots = [[f64; 9]; 3];

fn settings_path() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?;
    if cfg!(test) {
        return Some(glib::user_config_dir().join("stiftbreiten-test.json"));
    }
    if binary.file_name()?.to_str()? != "Rnote-Labortest" {
        return None;
    }
    Some(binary.with_file_name("stiftbreiten.json"))
}

fn read_slots() -> Option<Slots> {
    let path = settings_path()?;
    if path.is_symlink() {
        return None;
    }
    let slots: Slots = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    slots.iter().flatten().all(|v| valid(*v)).then_some(slots)
}

fn valid(width: f64) -> bool {
    (BrushConfig::STROKE_WIDTH_MIN..=BrushConfig::STROKE_WIDTH_MAX).contains(&width)
}

fn defaults(config: &BrushConfig) -> Slots {
    [
        config.marker_options.stroke_width,
        config.solid_options.stroke_width,
        config.textured_options.stroke_width,
    ]
    .map(|base| {
        std::array::from_fn(|i| {
            (base * if i >= 7 { 3. } else { 1. })
                .clamp(BrushConfig::STROKE_WIDTH_MIN, BrushConfig::STROKE_WIDTH_MAX)
        })
    })
}

fn buttons(window: &RnAppWindow) -> [RnColorSetter; 9] {
    let p = window.overlays().colorpicker();
    [
        p.setter_1(),
        p.setter_2(),
        p.setter_3(),
        p.setter_4(),
        p.setter_5(),
        p.setter_6(),
        p.setter_7(),
        p.setter_8(),
        p.setter_9(),
    ]
}

fn hints(window: &RnAppWindow, widths: &Slots) {
    let style = window.engine_config().read().pens_config.brush_config.style as usize;
    for (i, button) in buttons(window).iter().enumerate() {
        let w = format!("{:.1}", widths[style][i]).replace('.', ",");
        button.set_tooltip_text(Some(&format!("Stift {} · Stärke {w}", i + 1)));
    }
}

fn drawing(window: &RnAppWindow) -> bool {
    window
        .active_tab_canvas()
        .is_some_and(|c| c.engine_ref().current_pen_style_w_override() == PenStyle::Brush)
}

pub(crate) fn setup(window: &RnAppWindow) {
    let picker = window
        .overlays()
        .penssidebar()
        .brush_page()
        .stroke_width_picker();
    let data = Rc::new(Cell::new(read_slots().unwrap_or_else(|| {
        defaults(&window.engine_config().read().pens_config.brush_config)
    })));
    let slot = Rc::new(Cell::new([None::<usize>; 2]));
    hints(window, &data.get());
    for (index, button) in buttons(window).into_iter().enumerate() {
        button.connect_active_notify(clone!(
            #[weak]
            window,
            #[weak]
            picker,
            #[strong]
            data,
            #[strong]
            slot,
            move |button| {
                if !button.is_active()
                    || !drawing(&window)
                    || !window.overlays().colorpicker().stroke_color_pad_active()
                {
                    return;
                }
                let widths = data.get();
                // Stop the picker from mutating a shared quick-width button.
                picker.deselect_setters();

                let width = {
                    let mut cfg = window.engine_config().write();
                    let brush = &mut cfg.pens_config.brush_config;
                    let mut slots = slot.get();
                    let marker = brush.style == BrushStyle::Marker;
                    slots[usize::from(marker)] = Some(index);
                    slot.set(slots);
                    if marker || slots[1].is_none() {
                        brush.marker_options.stroke_width = widths[0][index];
                    }
                    if !marker {
                        brush.solid_options.stroke_width = widths[1][index];
                        brush.textured_options.stroke_width = widths[2][index];
                    }
                    widths[brush.style as usize][index]
                };
                picker.set_stroke_width(width);
            }
        ));
    }
    picker.connect_notify_local(
        Some("stroke-width"),
        clone!(
            #[weak]
            window,
            move |picker, _| {
                let style = window.engine_config().read().pens_config.brush_config.style as usize;
                let mut widths = data.get();
                let width = picker.stroke_width();
                let slots = slot.get();
                let index = if style == BrushStyle::Marker as usize {
                    slots[1].or(slots[0])
                } else {
                    slots[0]
                };
                if let Some(index) = index
                    && drawing(&window)
                    && valid(width)
                    && (widths[style][index] - width).abs() > 0.00001
                {
                    widths[style][index] = width;
                    data.set(widths);
                    if let Some(path) = settings_path()
                        && !path.is_symlink()
                        && let Ok(json) = serde_json::to_vec_pretty(&widths)
                        && let Err(err) = glib::file_set_contents(&path, &json)
                    {
                        tracing::warn!("Stiftbreiten nicht gespeichert: {err}");
                    }
                }
                hints(&window, &widths);
            }
        ),
    );
}

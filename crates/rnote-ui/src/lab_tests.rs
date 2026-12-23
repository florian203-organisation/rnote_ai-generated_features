use crate::{RnApp, RnAppWindow};
use gtk4::{gio, prelude::*};
use rnote_compose::{
    Color, PenPath, Style,
    penevent::PenEvent,
    penpath::{Element, Segment},
};
use rnote_engine::{
    engine::{EngineSnapshot, StrokeContent},
    pens::pensconfig::selectorconfig::SelectorStyle,
    strokes::{BrushStroke, Stroke, resize::ImageSizeOption},
};
use std::{sync::Arc, time::Instant};

fn point(x: f64, y: f64) -> Element {
    Element::new(na::vector![x, y], 0.6)
}

fn stroke(x: f64) -> Arc<Stroke> {
    let mut style = Style::default();
    style.set_stroke_color(Color::BLACK);
    style.set_stroke_width(3.0);
    let path = PenPath::new_w_segments(
        point(x, 100.),
        [Segment::LineTo {
            end: point(x + 20., 135.),
        }],
    );
    Arc::new(Stroke::BrushStroke(BrushStroke::from_penpath(path, style)))
}

fn check_colors(snapshot: EngineSnapshot, expected: Color) {
    let mut count = 0;
    for s in snapshot.stroke_components.values() {
        let Stroke::BrushStroke(b) = s.as_ref() else {
            panic!("unexpected stroke")
        };
        assert_eq!(b.style.stroke_width(), 3.);
        let target = if b.path.start.pos.x < 220. {
            expected
        } else {
            Color::BLACK
        };
        assert_eq!(b.style.stroke_color(), Some(target));
        count += 1;
    }
    assert_eq!(count, 3);
}

// Run in an isolated GTK session with GSETTINGS_BACKEND=memory.
#[test]
fn lasso_palette_undo_and_save() {
    assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("memory"));
    adw::init().unwrap();
    crate::setup_gresources().unwrap();
    let app = RnApp::new();
    app.register(gio::Cancellable::NONE).unwrap();
    assert_eq!(
        app.application_id().unwrap(),
        "com.github.flxzt.rnote.Labortest"
    );
    let window = RnAppWindow::new(app.upcast_ref());
    window.init();
    assert!(!window.autosave());
    assert!(window.lookup_action("selection-stroke-color").is_some());
    let canvas = window.active_tab_canvas().unwrap();
    let flags = canvas.engine_mut().insert_stroke_content(
        StrokeContent::default().with_strokes(vec![stroke(100.), stroke(155.), stroke(300.)]),
        na::vector![100., 100.],
        ImageSizeOption::RespectOriginalSize,
    );
    window.handle_widget_flags(flags, &canvas);
    let flags = canvas.engine_mut().deselect_all_strokes();
    window.handle_widget_flags(flags, &canvas);
    window
        .engine_config()
        .write()
        .pens_config
        .selector_config
        .style = SelectorStyle::Polygon;
    let _ = canvas.engine_mut().camera.set_size(na::vector![900., 800.]);
    assert!(canvas.engine_ref().nothing_selected());
    assert_eq!(canvas.engine_ref().selection_width_range(), None);
    assert!(
        !canvas
            .engine_mut()
            .change_selection_width(5., false)
            .store_modified
    );
    assert!(
        !canvas
            .engine_mut()
            .change_selection_stroke_colors(Color::RED)
            .store_modified
    );
    let palette = window.overlays().colorpicker();
    let brush_before = window
        .engine_config()
        .read()
        .pens_config
        .brush_config
        .solid_options
        .stroke_color;
    for (x, y) in [
        (65., 70.),
        (215., 65.),
        (210., 180.),
        (70., 180.),
        (65., 70.),
    ] {
        let (_, flags) = canvas.engine_mut().handle_pen_event(
            PenEvent::Down {
                element: point(x, y),
                modifier_keys: Default::default(),
            },
            None,
            Instant::now(),
        );
        window.handle_widget_flags(flags, &canvas);
    }
    let (_, flags) = canvas.engine_mut().handle_pen_event(
        PenEvent::Up {
            element: point(65., 70.),
            modifier_keys: Default::default(),
        },
        None,
        Instant::now(),
    );
    window.handle_widget_flags(flags, &canvas);
    assert_eq!(
        canvas.engine_ref().selection_stroke_color(),
        Some(Color::BLACK)
    );
    assert!(palette.stroke_color_pad_active());
    palette.setter_2().set_color(gtk4::gdk::RGBA::RED);
    palette.setter_2().emit_clicked();
    check_colors(canvas.engine_ref().take_snapshot(), Color::RED);
    assert_eq!(
        window
            .engine_config()
            .read()
            .pens_config
            .brush_config
            .solid_options
            .stroke_color,
        brush_before
    );
    assert!(
        !canvas
            .engine_mut()
            .change_selection_stroke_colors(Color::RED)
            .store_modified
    );
    let bytes =
        futures::executor::block_on(canvas.engine_ref().save_as_rnote_bytes("Test.rnote".into()))
            .unwrap()
            .unwrap();
    check_colors(
        futures::executor::block_on(EngineSnapshot::load_from_rnote_bytes(bytes)).unwrap(),
        Color::RED,
    );
    check_width_dialog(&window);
    let _ = canvas.engine_mut().undo(Instant::now());
    check_colors(canvas.engine_ref().take_snapshot(), Color::BLACK);
    let _ = canvas.engine_mut().redo(Instant::now());
    check_colors(canvas.engine_ref().take_snapshot(), Color::RED);
    check_slots(&window);
    check_hold_shapes();
    check_held_arrows();
    check_more_shapes();
    check_angle_and_symmetry();
    check_interior_angles();
    check_mixed_widths();
    check_live_preview(&window);
    check_marker_and_laser(&window);
    check_stickers_and_ruler(&window);
    check_direct_nodes(&window);
    window.close_force();
}

fn check_width_dialog(window: &RnAppWindow) {
    use adw::prelude::*;
    use gtk4::glib;
    let c = window.active_tab_canvas().unwrap();
    let wait = |ms| {
        glib::MainContext::default()
            .block_on(glib::timeout_future(std::time::Duration::from_millis(ms)))
    };
    window.present();
    wait(250);
    let pos = c.engine_ref().camera.transform() * na::point![120., 112.];
    assert!(c.engine_ref().selection_at_surface_point(pos.x, pos.y));
    assert!(
        !c.engine_ref()
            .selection_at_surface_point(pos.x + 1000., pos.y)
    );
    let wrapper = window.active_tab_wrapper().unwrap();
    let menu = wrapper.contextmenu().popover();
    let scroller = wrapper.scroller();
    let click = scroller
        .observe_controllers()
        .iter::<glib::Object>()
        .filter_map(|obj| obj.ok()?.downcast::<gtk4::GestureClick>().ok())
        .find(|g| {
            g.button() == gtk4::gdk::BUTTON_SECONDARY
                && g.propagation_phase() == gtk4::PropagationPhase::Capture
        })
        .unwrap();
    let on_scroll = c
        .compute_point(
            &scroller,
            &gtk4::graphene::Point::new(pos.x as f32, pos.y as f32),
        )
        .unwrap();
    let x = on_scroll.x() as f64;
    let y = on_scroll.y() as f64;
    click.emit_by_name::<()>("pressed", &[&1i32, &(x + 1000.), &y]);
    assert!(!menu.is_visible());
    click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
    assert!(menu.is_visible());
    menu.popdown();
    wait(200);
    let model = menu.menu_model().unwrap();
    assert_eq!(
        model.item_attribute_value(1, "action", None).unwrap().str(),
        Some("win.selection-stroke-width")
    );
    let range = || c.engine_ref().selection_width_range().unwrap();
    assert_eq!(range(), (3., 3.));
    let paths = |snap: EngineSnapshot| {
        let mut paths: Vec<_> = snap
            .stroke_components
            .values()
            .map(|s| {
                let Stroke::BrushStroke(b) = s.as_ref() else {
                    panic!("brush")
                };
                format!("{:?}", b.path)
            })
            .collect();
        paths.sort();
        paths
    };
    let before = paths(c.engine_ref().take_snapshot());
    for apply in [false, true] {
        gtk4::prelude::WidgetExt::activate_action(&menu, "win.selection-stroke-width", None)
            .unwrap();
        wait(250);
        let dialog = AdwApplicationWindowExt::visible_dialog(window)
            .unwrap()
            .downcast::<adw::AlertDialog>()
            .unwrap();
        let panel = dialog.extra_child().unwrap();
        let row = panel.first_child().unwrap();
        let mode = row
            .first_child()
            .unwrap()
            .downcast::<gtk4::DropDown>()
            .unwrap();
        let spin = row
            .last_child()
            .unwrap()
            .downcast::<gtk4::SpinButton>()
            .unwrap();
        let scale = row
            .next_sibling()
            .unwrap()
            .downcast::<gtk4::Scale>()
            .unwrap();
        assert_eq!(spin.value(), 3.);
        scale.set_value(0.);
        assert_eq!(spin.value(), 5.);
        mode.set_selected(1);
        assert_eq!(spin.value(), 100.);
        spin.set_value(150.);
        assert_eq!(range(), (3., 3.));
        if apply {
            dialog.set_close_response("apply");
        }
        dialog.close();
        wait(450);
        assert_eq!(range(), if apply { (4.5, 4.5) } else { (3., 3.) });
    }
    assert_eq!(paths(c.engine_ref().take_snapshot()), before);
    assert!(
        !c.engine_mut()
            .change_selection_width(100., true)
            .store_modified
    );
    assert!(
        !c.engine_mut()
            .change_selection_width(f64::NAN, false)
            .store_modified
    );
    assert!(
        c.engine_mut()
            .change_selection_width(6., false)
            .store_modified
    );
    let bytes =
        futures::executor::block_on(c.engine_ref().save_as_rnote_bytes("Breite.rnote".into()))
            .unwrap()
            .unwrap();
    let snap = futures::executor::block_on(EngineSnapshot::load_from_rnote_bytes(bytes)).unwrap();
    for s in snap.stroke_components.values() {
        let Stroke::BrushStroke(b) = s.as_ref() else {
            panic!("brush")
        };
        assert_eq!(
            b.style.stroke_width(),
            if b.path.start.pos.x < 220. { 6. } else { 3. }
        );
    }
    // Rnote clears the selection on undo, so inspect the document itself.
    let check_restored = || {
        let snap = c.engine_ref().take_snapshot();
        for s in snap.stroke_components.values() {
            let Stroke::BrushStroke(b) = s.as_ref() else {
                panic!("brush")
            };
            assert_eq!(
                b.style.stroke_width(),
                if b.path.start.pos.x < 220. { 4.5 } else { 3. }
            );
        }
    };
    let _ = c.engine_mut().undo(Instant::now());
    check_restored();
    let _ = c.engine_mut().undo(Instant::now());
    check_colors(c.engine_ref().take_snapshot(), Color::RED);
    let _ = c.engine_mut().redo(Instant::now());
    check_restored();
    let _ = c.engine_mut().undo(Instant::now());
}

// Exercise the real GTK frame clock. No further pen event arrives during the pause.
fn check_live_preview(window: &RnAppWindow) {
    use adw::prelude::*;
    use gtk4::glib;
    use std::time::Duration;
    // First run leaves the switch off. The second process must restore it.
    let row = window.sidebar().settings_panel().held_shape_snap_row();
    let snap = std::env::var_os("RNOTE_LAB_TEST_RELOAD").is_none();
    assert_eq!(row.is_active(), snap);
    assert_eq!(window.engine_config().read().disable_held_shape_snap, !snap);
    row.set_active(!snap);
    assert_eq!(window.engine_config().read().disable_held_shape_snap, snap);
    row.set_active(snap);
    let c = window.active_tab_canvas().unwrap();
    window.present();
    let wait = |ms| {
        glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(ms)));
    };
    wait(200);
    assert!(c.is_mapped());
    let clock = c.frame_clock().unwrap();
    let before = clock.frame_counter();
    for x in [80., 110., 130., 170.] {
        let (_, flags) = c.engine_mut().handle_pen_event(
            PenEvent::Down {
                element: point(x, 220.),
                modifier_keys: Default::default(),
            },
            None,
            Instant::now(),
        );
        window.handle_widget_flags(flags, &c);
    }
    let count = || c.engine_ref().take_snapshot().stroke_components.len();
    assert_eq!(count(), 4);
    assert!(c.engine_ref().animation.frame_in_flight());
    // Allow for a slow first frame on a software-rendered test display.
    for _ in 0..40 {
        wait(50);
        if !c.engine_ref().animation.frame_in_flight() {
            break;
        }
    }
    assert!(clock.frame_counter() > before);
    // The provisional fourth stroke is now a preview owned by the brush.
    assert_eq!(count(), 3);
    for event in [
        PenEvent::Down {
            element: point(88., 370.),
            modifier_keys: Default::default(),
        },
        PenEvent::Up {
            element: point(88., 370.),
            modifier_keys: Default::default(),
        },
    ] {
        let (_, flags) = c.engine_mut().handle_pen_event(event, None, Instant::now());
        window.handle_widget_flags(flags, &c);
        wait(80);
    }
    assert_eq!(count(), 4);
    assert!(c.engine_ref().take_snapshot().stroke_components.values().any(
        |s| matches!(s.as_ref(), Stroke::ShapeStroke(s) if (s.style.stroke_width() - 17.).abs() < 0.001)
    ));
    let saved = c.engine_ref().take_snapshot();
    let end = saved
        .stroke_components
        .values()
        .find_map(|s| match s.as_ref() {
            Stroke::ShapeStroke(s) => match &s.shape {
                rnote_compose::Shape::Line(l) => Some(l.end),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    assert!((end.x - if snap { 80. } else { 88. }).abs() < 1e-8);
    row.set_active(!snap);
}

fn check_slots(window: &RnAppWindow) {
    use rnote_engine::pens::{PenStyle, pensconfig::brushconfig::BrushStyle};
    let c = window.active_tab_canvas().unwrap();
    let flags = c.engine_mut().change_pen_style(PenStyle::Brush);
    window.handle_widget_flags(flags, &c);
    let page = window.overlays().penssidebar().brush_page();
    page.set_brush_style(BrushStyle::Solid);
    let sizes = page.stroke_width_picker();
    let p = window.overlays().colorpicker();
    assert!(!p.setter_2().is_active());
    p.setter_2().emit_clicked();
    assert!(p.setter_2().is_active());
    p.setter_1().emit_clicked();
    let first = sizes.stroke_width();
    let restored = std::env::var_os("RNOTE_LAB_TEST_RELOAD").is_some();
    if restored {
        assert_eq!(first, 4.5);
    }
    sizes.set_stroke_width(4.5);
    p.setter_8().emit_clicked();
    assert_eq!(
        sizes.stroke_width(),
        if restored { 17. } else { first * 3. }
    );
    sizes.set_stroke_width(17.);
    p.setter_9().emit_clicked();
    assert_eq!(sizes.stroke_width(), if restored { 9. } else { first * 3. });
    sizes.set_stroke_width(9.);
    p.setter_1().emit_clicked();
    assert_eq!(sizes.stroke_width(), 4.5);
    p.setter_8().emit_clicked();
    assert_eq!(sizes.stroke_width(), 17.);
    page.set_brush_style(BrushStyle::Marker);
    assert_eq!(sizes.stroke_width(), if restored { 22. } else { 36. });
    sizes.set_stroke_width(22.);
    page.set_brush_style(BrushStyle::Solid);
    assert_eq!(sizes.stroke_width(), 17.);
    let file = gtk4::glib::user_config_dir().join("stiftbreiten-test.json");
    let slots: [[f64; 9]; 3] = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(
        (slots[1][0], slots[1][7], slots[1][8], slots[0][7]),
        (4.5, 17., 9., 22.)
    );
}

fn draw(path: &[(f64, f64)], hold: bool, drag: Option<(f64, f64)>) -> Stroke {
    draw_configured(path, hold, drag, true, rnote_engine::pens::PenStyle::Brush)
}

fn draw_configured(
    path: &[(f64, f64)],
    hold: bool,
    drag: Option<(f64, f64)>,
    snap: bool,
    tool: rnote_engine::pens::PenStyle,
) -> Stroke {
    use std::time::Duration;
    let mut engine = rnote_engine::Engine::default();
    let cfg = rnote_engine::engine::EngineConfigShared::default();
    cfg.write().disable_held_shape_snap = !snap;
    cfg.write().pens_config.shaper_config.builder_type =
        rnote_compose::builders::ShapeBuilderType::Line;
    let _ = engine.install_config(&cfg, None);
    let _ = engine.change_pen_style(tool);
    let now = Instant::now();
    let start = if hold {
        now - Duration::from_secs(2)
    } else {
        now
    };
    for (i, &(x, y)) in path.iter().enumerate() {
        let _ = engine.handle_pen_event(
            PenEvent::Down {
                element: point(x, y),
                modifier_keys: Default::default(),
            },
            None,
            start + Duration::from_millis(i as u64 * 5),
        );
    }
    if engine.animation.process_frame() {
        engine.handle_animation_frame();
    }
    if let Some((x, y)) = drag {
        let _ = engine.handle_pen_event(
            PenEvent::Down {
                element: point(x, y),
                modifier_keys: Default::default(),
            },
            None,
            Instant::now(),
        );
    }
    let (x, y) = drag.unwrap_or(*path.last().unwrap());
    let _ = engine.handle_pen_event(
        PenEvent::Up {
            element: point(x, y),
            modifier_keys: Default::default(),
        },
        None,
        Instant::now() + Duration::from_millis(500),
    );
    let saved = engine.take_snapshot();
    assert_eq!(saved.stroke_components.len(), 1);
    let result = saved
        .stroke_components
        .values()
        .next()
        .unwrap()
        .as_ref()
        .clone();
    let _ = engine.undo(Instant::now());
    assert!(engine.take_snapshot().stroke_components.is_empty());
    let _ = engine.redo(Instant::now());
    assert_eq!(engine.take_snapshot().stroke_components.len(), 1);
    result
}

fn check_hold_shapes() {
    use rnote_compose::Shape;
    let line = [(100., 100.), (130., 101.), (174., 99.), (200., 100.)];
    assert!(matches!(draw(&line, false, None), Stroke::BrushStroke(_)));
    let Stroke::ShapeStroke(s) = draw(&line, true, Some((100., 280.))) else {
        panic!("line")
    };
    let Shape::Line(l) = s.shape else {
        panic!("line")
    };
    assert!((l.end - na::vector![100., 280.]).norm() < 0.001);
    assert!((l.start - na::vector![100., 100.]).norm() < 0.001);
    let square = [
        (100., 100.),
        (198., 102.),
        (200., 200.),
        (102., 199.),
        (100., 100.),
    ];
    let Stroke::ShapeStroke(s) = draw(&square, true, Some((250., 50.))) else {
        panic!("square")
    };
    let Shape::Rectangle(r) = s.shape else {
        panic!("square")
    };
    assert!((r.cuboid.half_extents.x - r.cuboid.half_extents.y).abs() < 0.01);
    assert!((r.cuboid.half_extents.x - 100.).abs() < 4.);
    assert!(r.transform.affine.matrix()[(0, 1)].abs() > 0.95);
    let circle: Vec<_> = (0..=48)
        .map(|i| {
            let a = i as f64 * std::f64::consts::TAU / 48.;
            let radius = 50. + 1.2 * (5. * a).sin();
            (150. + radius * a.cos(), 150. + radius * a.sin())
        })
        .collect();
    let Stroke::ShapeStroke(s) = draw(&circle, true, Some((245., 150.))) else {
        panic!("circle")
    };
    let Shape::Ellipse(e) = s.shape else {
        panic!("circle")
    };
    assert_eq!(e.radii.x, e.radii.y);
    assert!((e.radii.x - 95.).abs() < 2.);
    assert!(matches!(
        draw(&[(90., 90.), (95., 94.)], true, None),
        Stroke::BrushStroke(_)
    ));
    assert!(matches!(
        draw(&[(100., 100.), (150., 160.), (225., 110.)], true, None),
        Stroke::BrushStroke(_)
    ));
}

fn check_held_arrows() {
    use rnote_compose::Shape;
    use rnote_engine::pens::PenStyle;
    let tail = (80., 150.);
    let tip = (220., 150.);
    let top = (196., 135.);
    let bottom = (201., 168.);
    let open = [tail, tip, top, tip, bottom];
    let arrow = |path: &[(f64, f64)], drag, snap| {
        let Stroke::ShapeStroke(s) = draw_configured(path, true, drag, snap, PenStyle::Brush)
        else {
            panic!("no arrow for {path:?}")
        };
        let Shape::Arrow(a) = s.shape else {
            panic!("unexpected shape for {path:?}")
        };
        a
    };
    for mut path in [
        open.to_vec(),
        vec![tail, tip, bottom, top, tip],
        vec![tail, tip, top, bottom],
        vec![tail, (125., 155.), (194., 148.), bottom, tip, top],
        vec![tail, (165., 144.), tip, (190., 140.), (213., 152.), bottom],
        vec![tail, tip, (211., 144.), tip, (210., 155.)],
    ] {
        for _ in 0..2 {
            let a = arrow(&path, None, true);
            assert!((a.start - na::vector![80., 150.]).norm() < 1e-7);
            assert!((a.tip - na::vector![220., 150.]).norm() < 1e-7);
            path.reverse();
        }
    }
    let _ = arrow(&[tail, tip, top], None, true);
    // Rotate and enlarge about the tail while the pen rests on the lower wing.
    let a = arrow(&open, Some((53., 331.5)), true);
    assert_eq!(a.start, na::vector![80., 150.]);
    assert!((a.tip - na::vector![80., 360.]).norm() < 1e-7);
    let sloping = [tail, (220., 158.), top, (220., 158.), bottom];
    assert!((arrow(&sloping, None, true).tip.y - 150.).abs() < 1e-7);
    assert!((arrow(&sloping, None, false).tip.y - 158.).abs() < 1e-7);
    assert!(matches!(draw(&open, false, None), Stroke::BrushStroke(_)));
    let Stroke::ShapeStroke(s) = draw_configured(&open, true, None, true, PenStyle::Shaper) else {
        panic!("native line tool")
    };
    assert!(matches!(s.shape, Shape::Line(_)));
    // An isolated head, a check mark and a tiny scribble stay freehand.
    for path in [
        [top, tip, bottom],
        [(70., 120.), (107., 168.), (220., 80.)],
        [tail, (93., 150.), (88., 142.)],
    ] {
        assert!(matches!(draw(&path, true, None), Stroke::BrushStroke(_)));
    }
    let Stroke::ShapeStroke(s) = draw(&[tail, tip, (218., 152.)], true, None) else {
        panic!("line with jitter")
    };
    assert!(matches!(s.shape, Shape::Line(_)));
}

fn check_mixed_widths() {
    use rnote_compose::{Shape, shapes::Line};
    use rnote_engine::strokes::ShapeStroke;
    let mut engine = rnote_engine::Engine::default();
    let mut thick = Style::default();
    thick.set_stroke_width(8.);
    let line = Shape::Line(Line::new(na::vector![255., 110.], na::vector![298., 180.]));
    let shape = Arc::new(Stroke::ShapeStroke(ShapeStroke::new(line, thick)));
    let _ = engine.insert_stroke_content(
        StrokeContent::default().with_strokes(vec![stroke(110.), shape]),
        na::vector![100., 100.],
        ImageSizeOption::RespectOriginalSize,
    );
    assert_eq!(engine.selection_width_range(), Some((3., 8.)));
    assert!(engine.change_selection_width(150., true).store_modified);
    assert_eq!(engine.selection_width_range(), Some((4.5, 12.)));
    assert!(engine.change_selection_width(2., false).store_modified);
    assert_eq!(engine.selection_width_range(), Some((2., 2.)));
    assert!(!engine.change_selection_width(2., false).store_modified);
}

fn check_more_shapes() {
    use rnote_compose::Shape;
    use std::f64::consts::TAU;
    let shape = |pts: &[(f64, f64)], drag| {
        let Stroke::ShapeStroke(s) = draw(pts, true, drag) else {
            panic!("no fit at {:?}", pts.first())
        };
        s.shape
    };
    let triangle = [
        (90., 190.),
        (123., 145.),
        (158., 90.),
        (220., 196.),
        (90., 190.),
    ];
    let Shape::Polygon(t) = shape(&triangle, None) else {
        panic!("triangle")
    };
    assert_eq!(t.path.len(), 2);
    let Shape::Polygon(t2) = shape(&triangle, Some((330., 280.))) else {
        panic!("drag triangle")
    };
    assert!((t2.path[0] - t2.start).norm() > 1.8 * (t.path[0] - t.start).norm());
    let para = [
        (52., 176.),
        (97., 82.),
        (219., 84.),
        (177., 175.),
        (56., 178.),
    ];
    let Shape::Polygon(p) = shape(&para, Some((65., 60.))) else {
        panic!("parallelogram")
    };
    assert_eq!(p.path.len(), 3);
    assert!((p.start + p.path[1] - p.path[0] - p.path[2]).norm() < 0.001);
    for n in [5, 10] {
        let mut star: Vec<_> = (0..=n)
            .map(|i| {
                let a = 0.6 - TAU * i as f64 * if n == 5 { 0.4 } else { 0.1 };
                let r = if n == 10 && i % 2 == 1 { 29. } else { 73. };
                (
                    160. + r * a.cos() + 2. * (i as f64).sin(),
                    200. + r * a.sin(),
                )
            })
            .collect();
        star.reverse();
        let Shape::Polygon(poly) = shape(&star, Some((200., 350.))) else {
            panic!("star {n}")
        };
        assert_eq!(poly.path.len() + 1, n);
    }
    let oval = |ry: f64, noise: f64, sweep: f64| -> Vec<_> {
        (0..=72)
            .map(|i| {
                let a = TAU * i as f64 / 72. * sweep;
                let q = na::Rotation2::new(0.65)
                    * na::vector![78. * a.cos(), ry * a.sin()]
                    * (1. + noise * (3. * a + 0.6).sin());
                (180. + q.x, 185. + q.y)
            })
            .collect()
    };
    // A lopsided, noticeably open circle, with enough variation to fail the old radial test.
    let rough = oval(66., 0.15, 0.895);
    let Shape::Ellipse(circle) = shape(&rough, None) else {
        panic!("rough circle")
    };
    assert_eq!(circle.radii.x, circle.radii.y);
    let tilted = oval(36., 0.045, 1.);
    let Shape::Ellipse(e) = shape(&tilted, None) else {
        panic!("tilted ellipse")
    };
    assert!((e.radii.x - 78.).abs() < 3. && (e.radii.y - 36.).abs() < 3.);
    assert!((e.transform.affine.matrix()[(0, 0)].abs() - 0.65_f64.cos()).abs() < 0.07);
    let Shape::Ellipse(e) = shape(&tilted, Some((180., 340.))) else {
        panic!("dragged ellipse")
    };
    assert!(e.radii.x > 140. && e.radii.y > 60.);
    assert!(matches!(
        draw(&oval(76., 0., 0.65), true, None),
        Stroke::BrushStroke(_)
    ));
    assert!(matches!(draw(&para, false, None), Stroke::BrushStroke(_)));
    assert!(matches!(
        draw(
            &[
                (60., 80.),
                (130., 90.),
                (240., 80.),
                (172., 86.),
                (60., 80.)
            ],
            true,
            None
        ),
        Stroke::BrushStroke(_)
    ));
}

fn check_angle_and_symmetry() {
    use rnote_compose::Shape;
    use rnote_engine::pens::PenStyle;
    let endpoint = |degrees: f64| {
        let a = degrees.to_radians();
        (200. + 120. * a.cos(), 200. + 120. * a.sin())
    };
    for base in [0., 90., 180., 270.] {
        for offset in [-5.01, -5., 0., 5., 5.01] {
            let raw = endpoint(base + offset);
            let target = if offset.abs() <= 5. {
                endpoint(base)
            } else {
                raw
            };
            for drag in [false, true] {
                let pts = [(200., 200.), if drag { endpoint(37.) } else { raw }];
                let Stroke::ShapeStroke(s) = draw(&pts, true, drag.then_some(raw)) else {
                    panic!("held line")
                };
                let Shape::Line(l) = s.shape else {
                    panic!("held line")
                };
                assert_eq!(l.start, na::vector![200., 200.]);
                assert!(
                    (l.end - na::vector![target.0, target.1]).norm() < 1e-7,
                    "{base} + {offset}, drag {drag}: {l:?}"
                );
            }
        }
    }
    for (enabled, tool) in [
        (false, PenStyle::Brush),
        (true, PenStyle::Shaper),
        (false, PenStyle::Shaper),
    ] {
        let pts = [(200., 200.), endpoint(3.)];
        let Stroke::ShapeStroke(s) = draw_configured(&pts, true, None, enabled, tool) else {
            panic!("line")
        };
        let Shape::Line(l) = s.shape else {
            panic!("line")
        };
        assert!((l.end.y - pts[1].1).abs() < 1e-8);
    }

    let convert = |points: &[(f64, f64)]| {
        let Stroke::ShapeStroke(s) = draw(points, true, None) else {
            panic!("no held shape: {points:?}")
        };
        s.shape
    };
    let Shape::Rectangle(square) = convert(&[
        (100., 100.),
        (201., 105.),
        (196., 201.),
        (95., 196.),
        (100., 100.),
    ]) else {
        panic!("square")
    };
    assert_eq!(square.cuboid.half_extents.x, square.cuboid.half_extents.y);
    assert!(square.transform.affine.matrix()[(0, 1)].abs() < 1e-7);
    let Shape::Rectangle(rect) = convert(&[
        (70., 80.),
        (210., 80.),
        (210., 165.),
        (70., 165.),
        (70., 80.),
    ]) else {
        panic!("rectangle")
    };
    assert!(rect.cuboid.half_extents.max() > 1.4 * rect.cuboid.half_extents.min());
    let sides = |points: &[(f64, f64)]| {
        let Shape::Polygon(p) = convert(points) else {
            panic!("polygon: {points:?}")
        };
        let mut v = vec![p.start];
        v.extend(p.path);
        let mut lengths: Vec<_> = (0..v.len())
            .map(|i| (v[i] - v[(i + 1) % v.len()]).norm())
            .collect();
        lengths.sort_by(f64::total_cmp);
        lengths
    };
    let rhombus = sides(&[
        (90., 90.),
        (190., 93.),
        (232., 178.),
        (132., 175.),
        (90., 90.),
    ]);
    assert_eq!(rhombus.len(), 4);
    assert!((rhombus[3] - rhombus[0]).abs() < 1e-7);
    let para = sides(&[
        (90., 90.),
        (230., 93.),
        (272., 178.),
        (132., 175.),
        (90., 90.),
    ]);
    assert!(para[3] > 1.25 * para[0]);
    let tri = sides(&[(80., 210.), (163., 85.), (240., 210.), (80., 210.)]);
    assert_eq!(tri.len(), 3);
    assert!(tri.windows(2).any(|s| (s[1] - s[0]).abs() < 1e-7));
    let uneven = sides(&[(60., 210.), (110., 110.), (275., 210.), (60., 210.)]);
    assert!(uneven.windows(2).all(|s| (s[1] - s[0]).abs() > 1.));
}

// Hold, rotate and resize both kinds of shape. The interior angle is independent
// of horizontal/vertical snapping and of the direction the outline was traced.
fn check_interior_angles() {
    use rnote_compose::Shape;
    use rnote_engine::pens::PenStyle;
    for angle in [
        69.99_f64, 70., 70.01, 75., 80., 85., 90., 95., 100., 105., 109.99, 110., 110.01,
    ] {
        let right = (70. ..=110.).contains(&angle);
        for quad in [false, true] {
            for equal in [false, true] {
                let turn = na::Rotation2::new(0.39_f64);
                let start = na::vector![180., 120.];
                let u = turn * na::vector![128., 0.];
                // Keep both other angles below 70° to isolate this boundary.
                let w =
                    na::Rotation2::new(angle.to_radians()) * u * if equal { 0.96 } else { 0.75 };
                let mut pts = vec![start, start + u];
                if quad {
                    pts.push(start + u + w);
                }
                pts.extend([start + w, start]);
                if equal {
                    pts.reverse();
                }
                let pts = pts.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>();
                let drag = (!equal).then_some((337., 218.));
                let Stroke::ShapeStroke(s) =
                    draw_configured(&pts, true, drag, equal, PenStyle::Brush)
                else {
                    panic!("missing shape at {angle} degrees, quad={quad}, equal={equal}")
                };
                match s.shape {
                    Shape::Rectangle(r) => {
                        assert!(quad && right, "unexpected rectangle at {angle}");
                        let h = r.cuboid.half_extents;
                        assert_eq!(h.x == h.y, equal);
                    }
                    Shape::Polygon(p) => {
                        let mut v = vec![p.start];
                        v.extend(p.path);
                        let n = v.len();
                        assert_eq!(n, if quad { 4 } else { 3 });
                        assert!(!quad || !right, "missed rectangle at {angle}");
                        let mut found = false;
                        for k in 0..n {
                            let a = v[(k + 1) % n] - v[k];
                            let b = v[(k + n - 1) % n] - v[k];
                            if a.normalize().dot(&b.normalize()).abs() < 1e-9 {
                                assert_eq!((a.norm() - b.norm()).abs() < 1e-7, equal);
                                found = true;
                            }
                        }
                        assert_eq!(
                            found, right,
                            "interior angle {angle}, quad={quad}, equal={equal}"
                        );
                    }
                    _ => panic!("unexpected shape at {angle}"),
                }
            }
        }
    }
}

fn check_marker_and_laser(window: &RnAppWindow) {
    use adw::prelude::*;
    use gtk4::{glib, subclass::prelude::ObjectSubclassIsExt};
    use rnote_engine::{
        pens::{
            PenStyle,
            pensconfig::{brushconfig::BrushStyle, toolsconfig::ToolStyle},
        },
        strokes::TextStroke,
    };
    use std::time::Duration;
    let wait =
        |ms| glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(ms)));
    let overlays = window.overlays();
    let picker = overlays.penpicker();
    let ui = overlays.imp();
    let c = window.active_tab_canvas().unwrap();
    let settings = window.sidebar().settings_panel();
    let row = settings.imp().laser_delay_row.get();
    let reload = std::env::var_os("RNOTE_LAB_TEST_RELOAD").is_some();
    assert_eq!(row.value(), if reload { 1. } else { 1.5 });
    assert_eq!(
        window.engine_config().read().laser_delay().as_secs_f64(),
        row.value()
    );
    window.unmaximize();
    let (width, height) = if reload { (760, 920) } else { (1180, 780) };
    window.set_default_size(width, height);
    wait(300);

    let send = |x, y, down| {
        let element = point(x, y);
        let event = if down {
            PenEvent::Down {
                element,
                modifier_keys: Default::default(),
            }
        } else {
            PenEvent::Up {
                element,
                modifier_keys: Default::default(),
            }
        };
        let (_, flags) = c.engine_mut().handle_pen_event(event, None, Instant::now());
        let dirty = flags.store_modified;
        window.handle_widget_flags(flags, &c);
        dirty
    };
    let saved = || {
        let bytes =
            futures::executor::block_on(c.engine_ref().save_as_rnote_bytes("Test.rnote".into()))
                .unwrap()
                .unwrap();
        futures::executor::block_on(EngineSnapshot::load_from_rnote_bytes(bytes)).unwrap()
    };
    let text = Arc::new(Stroke::TextStroke(TextStroke::new(
        "Text und Handschrift".to_string(),
        na::vector![0., 0.],
        Default::default(),
    )));
    let flags = c.engine_mut().insert_stroke_content(
        StrokeContent::default().with_strokes(vec![text]),
        na::vector![95., 100.],
        ImageSizeOption::RespectOriginalSize,
    );
    window.handle_widget_flags(flags, &c);
    let flags = c.engine_mut().deselect_all_strokes();
    window.handle_widget_flags(flags, &c);
    picker.imp().brush_toggle.emit_clicked();
    let original = window
        .engine_config()
        .read()
        .pens_config
        .brush_config
        .solid_options
        .stroke_color
        .unwrap();
    let original_width = window
        .engine_config()
        .read()
        .pens_config
        .brush_config
        .solid_options
        .stroke_width;
    picker.imp().marker_toggle.emit_clicked();
    assert_eq!(window.pen_style(), PenStyle::Brush);
    assert_eq!(
        window.engine_config().read().pens_config.brush_config.style,
        BrushStyle::Marker
    );
    assert!(picker.imp().marker_toggle.is_active());
    let check_marker = |snap: EngineSnapshot| {
        use rnote_engine::store::chrono_comp::StrokeLayer;
        assert!(
            snap.stroke_components
                .values()
                .any(|s| matches!(s.as_ref(), Stroke::TextStroke(_)))
        );
        let mut found = 0;
        for (k, s) in snap.stroke_components.iter() {
            if snap.chrono_components[k].layer == StrokeLayer::UserLayer(1) {
                let Stroke::BrushStroke(b) = s.as_ref() else {
                    panic!("no marker")
                };
                let color = b.style.stroke_color().unwrap();
                assert!(color.r > 0.9 && color.g > 0.7 && color.b < 0.1);
                assert!((color.a - 0.30).abs() < 0.001);
                found += 1;
            }
        }
        assert_eq!(found, 1);
    };
    for x in [80., 115., 150., 200., 245., 285.] {
        send(x, 115., true);
    }
    check_marker(c.engine_ref().take_snapshot());
    send(285., 115., false);
    check_marker(saved());
    overlays.colorpicker().setter_2().emit_clicked();
    picker.imp().brush_toggle.emit_clicked();
    assert_eq!(
        window.engine_config().read().pens_config.brush_config.style,
        BrushStyle::Solid
    );
    assert!(
        window
            .engine_config()
            .read()
            .pens_config
            .brush_config
            .solid_options
            .stroke_color
            .unwrap()
            .approx_eq_f32(original)
    );
    assert_eq!(
        window
            .engine_config()
            .read()
            .pens_config
            .brush_config
            .solid_options
            .stroke_width,
        original_width
    );

    let count = saved().stroke_components.len();
    picker.imp().laser_toggle.emit_clicked();
    assert_eq!(window.pen_style(), PenStyle::Tools);
    assert_eq!(
        window.engine_config().read().pens_config.tools_config.style,
        ToolStyle::Laser
    );
    assert!(picker.imp().laser_toggle.is_active());
    assert!(!ui.laser_controls.is_visible());
    for (x, y) in [(160., 160.), (220., 215.), (301., 137.), (450., 225.)] {
        assert!(!send(x, y, true));
    }
    wait(150);
    assert!(ui.laser_lock.is_mapped() && !ui.laser_lock.is_sensitive());
    assert!(c.engine_ref().laser.drawing());
    assert!(!send(450., 225., false));
    wait(170);
    assert!(ui.laser_lock.is_sensitive());
    let pos = ui.laser_controls.compute_bounds(&overlays).unwrap();
    let bar = picker.compute_bounds(&overlays).unwrap();
    eprintln!(
        "Laser layout {}x{} lock={pos:?} bar={bar:?}",
        overlays.width(),
        overlays.height()
    );
    assert!(pos.x() >= bar.x() + bar.width() || pos.y() + pos.height() <= bar.y());
    assert!(pos.x() + pos.width() > overlays.width() as f32 - 36.);
    assert!(pos.y() + pos.height() > overlays.height() as f32 - 100.);
    assert!(pos.width() >= 38. && pos.height() >= 38.);
    if let Some(dir) = std::env::var_os("RNOTE_LAB_CAPTURE") {
        let snapshot = gtk4::Snapshot::new();
        gtk4::WidgetPaintable::new(Some(window)).snapshot(
            &snapshot,
            window.width() as f64,
            window.height() as f64,
        );
        let node = snapshot.to_node().unwrap();
        window
            .renderer()
            .unwrap()
            .render_texture(&node, None)
            .save_to_png(std::path::PathBuf::from(dir).join(format!("laser-{width}.png")))
            .unwrap();
    }
    ui.laser_lock.emit_clicked();
    wait(100);
    assert!(ui.laser_unlock.is_mapped());
    assert_eq!(c.engine_ref().laser.locked_count(), 1);
    assert!(!c.engine_ref().laser.has_pending());
    row.set_value(1.);
    assert_eq!(
        window.engine_config().read().laser_delay(),
        Duration::from_secs(1)
    );
    let mark = |x| {
        assert!(!send(x, 185., true));
        assert!(!send(x + 47., 275., true));
        assert!(!send(x + 47., 275., false));
    };
    mark(250.);
    wait(630);
    mark(310.);
    wait(550);
    assert!(c.engine_ref().laser.has_pending());
    wait(600);
    assert!(!c.engine_ref().laser.has_pending());
    assert_eq!(c.engine_ref().laser.locked_count(), 1);
    mark(380.);
    wait(120);
    ui.laser_lock.emit_clicked();
    wait(120);
    assert!(ui.laser_groups.is_mapped());
    assert_eq!(c.engine_ref().laser.locked_count(), 2);
    assert_eq!(saved().stroke_components.len(), count);
    picker.imp().brush_toggle.emit_clicked();
    assert_eq!(c.engine_ref().laser.locked_count(), 2);
    let old = window.active_tab_page().unwrap();
    window.append_wrapper_new_tab(&window.new_canvas_wrapper());
    wait(200);
    assert!(!ui.laser_controls.is_visible());
    assert_eq!(
        window
            .active_tab_canvas()
            .unwrap()
            .engine_ref()
            .laser
            .locked_count(),
        0
    );
    overlays.tabview().set_selected_page(&old);
    wait(250);
    assert!(ui.laser_groups.is_mapped());
    ui.laser_groups.popup();
    wait(140);
    let pop = ui.laser_groups.popover().unwrap();
    let scroller = pop
        .child()
        .unwrap()
        .downcast::<gtk4::ScrolledWindow>()
        .unwrap();
    let list = scroller
        .child()
        .unwrap()
        .downcast::<gtk4::Viewport>()
        .unwrap()
        .child()
        .unwrap();
    let latest = list
        .first_child()
        .unwrap()
        .next_sibling()
        .unwrap()
        .downcast::<gtk4::Button>()
        .unwrap();
    latest.emit_clicked();
    wait(160);
    assert_eq!(c.engine_ref().laser.locked_count(), 1);
    ui.laser_unlock.emit_clicked();
    wait(80);
    assert!(!ui.laser_controls.is_visible());
    assert_eq!(c.engine_ref().laser.locked_count(), 0);
    assert_eq!(saved().stroke_components.len(), count);
    let flags = c.engine_mut().select_all_strokes();
    window.handle_widget_flags(flags, &c);
    let _ = c.engine_mut().change_selection_stroke_colors(Color::RED);
    let snap = c.engine_ref().take_snapshot();
    assert!(snap.stroke_components.values().any(|s| matches!(s.as_ref(),Stroke::BrushStroke(b) if b.style.stroke_color().is_some_and(|c| c.r>0.95 && c.g<0.1 && (c.a-0.3).abs()<0.001))));
}

fn check_stickers_and_ruler(window: &RnAppWindow) {
    use adw::prelude::*;
    use gtk4::{glib, subclass::prelude::ObjectSubclassIsExt};
    let wait = |ms| {
        glib::MainContext::default()
            .block_on(glib::timeout_future(std::time::Duration::from_millis(ms)))
    };
    let capture = |name: &str, widget: &gtk4::Widget| {
        if let Some(dir) = std::env::var_os("RNOTE_LAB_CAPTURE") {
            let snapshot = gtk4::Snapshot::new();
            gtk4::WidgetPaintable::new(Some(widget)).snapshot(
                &snapshot,
                widget.width() as f64,
                widget.height() as f64,
            );
            let node = snapshot.to_node().unwrap();
            window
                .renderer()
                .unwrap()
                .render_texture(&node, None)
                .save_to_png(
                    std::path::PathBuf::from(dir).join(format!("{name}-{}.png", window.width())),
                )
                .unwrap();
        }
    };
    let reload = std::env::var_os("RNOTE_LAB_TEST_RELOAD").is_some();
    let o = window.overlays();
    let picker = o.penpicker();
    let c = window.active_tab_canvas().unwrap();
    let prefs = window.sidebar().settings_panel();
    let sticker = &picker.imp().sticker_button;
    assert_eq!(sticker.is_visible(), !reload);
    prefs.imp().show_sticker_row.set_active(true);
    assert!(sticker.is_visible());
    let original_count = c.engine_ref().take_snapshot().stroke_components.len();
    let size = c
        .engine_ref()
        .extract_selection_content()
        .unwrap()
        .size()
        .unwrap();
    // The restart intentionally changes pen widths and angle snapping. Compare
    // the paste against the actual saved original, not the new sample drawing.
    let reference = glib::user_config_dir().join("sticker-size-test.json");
    if !reload {
        std::fs::write(&reference, serde_json::to_vec(&[size.x, size.y]).unwrap()).unwrap();
    }
    let [w, h]: [f64; 2] = serde_json::from_slice(&std::fs::read(reference).unwrap()).unwrap();
    let expected = na::vector![w, h];
    sticker.popup();
    wait(220);
    let menu = sticker.popover().unwrap();
    if !reload {
        let panel = menu.child().unwrap();
        let entry = panel
            .first_child()
            .unwrap()
            .next_sibling()
            .unwrap()
            .downcast::<gtk4::Entry>()
            .unwrap();
        entry.set_text("Beispiel");
        entry
            .next_sibling()
            .unwrap()
            .downcast::<gtk4::Button>()
            .unwrap()
            .emit_clicked();
        wait(180);
    }
    assert_eq!(
        std::fs::read_dir(crate::penpicker::lab_file("Sticker").unwrap())
            .unwrap()
            .count(),
        1
    );
    let insert = || {
        let scroll = menu
            .child()
            .unwrap()
            .last_child()
            .unwrap()
            .downcast::<gtk4::ScrolledWindow>()
            .unwrap();
        let list = scroll
            .child()
            .unwrap()
            .downcast::<gtk4::Viewport>()
            .unwrap()
            .child()
            .unwrap();
        let row = list.first_child().unwrap();
        row.first_child()
            .unwrap()
            .downcast::<gtk4::Button>()
            .unwrap()
            .emit_clicked();
        wait(260);
        let ui = o.imp();
        assert!(ui.sticker_target.is_mapped() && ui.sticker_hint.is_mapped());
        assert_eq!(ui.sticker_name.text(), "Beispiel");
        assert!(sticker.has_css_class("suggested-action"));
    };
    let place = |x: f64, y: f64| {
        let c = window.active_tab_canvas().unwrap();
        let target = &o.imp().sticker_target;
        assert!(
            o.pick(x, y, gtk4::PickFlags::DEFAULT)
                .is_some_and(|w| w == target.get())
        );
        let pt = target
            .compute_point(&c, &gtk4::graphene::Point::new(x as f32, y as f32))
            .unwrap();
        let expected = (c.engine_ref().camera.transform().inverse()
            * na::point![f64::from(pt.x()), f64::from(pt.y())])
        .coords;
        let tap = target
            .observe_controllers()
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .find_map(|o| o.downcast::<gtk4::GestureClick>().ok())
            .unwrap();
        tap.emit_by_name::<()>("released", &[&1i32, &x, &y]);
        wait(160);
        assert!(!target.is_visible() && !sticker.has_css_class("suggested-action"));
        let pasted = c
            .engine_ref()
            .extract_selection_content()
            .unwrap()
            .bounds()
            .unwrap();
        assert!(
            (pasted.center().coords - expected).norm() < 0.1,
            "{pasted:?} expected {expected:?}"
        );
    };
    capture("sticker", menu.upcast_ref());
    insert();
    capture("platzieren", window.upcast_ref());
    assert_eq!(
        c.engine_ref().take_snapshot().stroke_components.len(),
        original_count
    );
    o.imp().sticker_cancel.emit_clicked();
    assert!(!o.imp().sticker_target.is_visible());
    sticker.popup();
    wait(180);
    insert();
    place(452., 385.);
    assert_eq!(
        c.engine_ref().take_snapshot().stroke_components.len(),
        original_count * 2
    );
    let copied = c.engine_ref().extract_selection_content().unwrap();
    assert_eq!(copied.strokes.len(), original_count);
    let copied_size = copied.size().unwrap();
    assert!(
        (copied_size - expected).norm() < 0.1,
        "original={expected:?} now={copied_size:?} new drawing={size:?}"
    );
    assert!(
        copied
            .strokes
            .iter()
            .any(|s| matches!(s.as_ref(), Stroke::TextStroke(_)))
    );
    assert!(
        copied
            .strokes
            .iter()
            .any(|s| matches!(s.as_ref(), Stroke::BrushStroke(_)))
    );
    let _ = c.engine_mut().undo(Instant::now());
    assert_eq!(
        c.engine_ref().take_snapshot().stroke_components.len(),
        original_count
    );
    let wrapper = window.new_canvas_wrapper();
    window.append_wrapper_new_tab(&wrapper);
    wait(240);
    sticker.popup();
    wait(200);
    insert();
    assert!(
        wrapper
            .canvas()
            .engine_ref()
            .take_snapshot()
            .stroke_components
            .is_empty()
    );
    place(385., 350.);
    let c = wrapper.canvas();
    assert_eq!(
        c.engine_ref().take_snapshot().stroke_components.len(),
        original_count
    );
    // A marker in the pasted sticker must still behave as a marker if
    // the whole selection is recolored, even in a different document.
    let _ = c.engine_mut().change_selection_stroke_colors(Color::BLACK);
    let snap = c.engine_ref().take_snapshot();
    let mut markers = 0;
    for (key, stroke) in snap.stroke_components.iter() {
        if snap.chrono_components[key].layer
            == rnote_engine::store::chrono_comp::StrokeLayer::UserLayer(1)
        {
            let Stroke::BrushStroke(b) = stroke.as_ref() else {
                panic!("missing marker")
            };
            let ink = b.style.stroke_color().unwrap();
            assert!(ink.r < 0.01 && (ink.a - 0.30).abs() < 0.001);
            markers += 1;
        }
    }
    assert_eq!(markers, 1);
    prefs.imp().show_sticker_row.set_active(false);
    assert!(!sticker.is_visible());
    if reload {
        prefs.imp().show_sticker_row.set_active(true);
    }
    picker.imp().brush_toggle.emit_clicked();
    assert!(picker.imp().ruler_toggle.is_mapped());
    picker.imp().ruler_toggle.emit_clicked();
    wait(180);
    let ruler = o.ruler();
    assert!(ruler.is_mapped());
    assert!(ruler.width() > 400 && ruler.height() > 400);
    let mm = ruler.mm();
    let dpi = c.engine_ref().document.config.format.dpi();
    assert!((mm * 25.4 - dpi * c.engine_ref().camera.total_zoom()).abs() < 1e-6);
    let _ = c.engine_mut().camera.zoom_temporarily_to(1.5);
    wait(130);
    assert!((ruler.mm() - 1.5 * mm).abs() < 0.001);
    let _ = c.engine_mut().camera.zoom_temporarily_to(1.);
    let half = ruler.half();
    let w = ruler.width() as f64;
    let resize = |target: f64| {
        ruler.begin_pinch();
        ruler.pinch(target / ruler.half());
        ruler.end_pinch();
    };
    resize(half * 1.6);
    assert!((ruler.half() - (half * 1.6).min(w / 2.)).abs() < 0.01);
    resize(w * 3.);
    assert!((ruler.half() - w / 2.).abs() < 0.01);
    wait(140);
    capture("lineal-breit", window.upcast_ref());
    resize(30.);
    assert!((ruler.half() - 104.).abs() < 0.01);
    wait(140);
    capture("lineal-kurz", window.upcast_ref());
    resize(half);
    assert!(ruler.half() < w / 2.);
    wait(120);
    let initial = ruler.center();
    let at = |p: na::Vector2<f64>| o.pick(p.x, p.y, gtk4::PickFlags::DEFAULT);
    assert!(at(initial).is_some_and(|w| w == ruler));
    assert!(at(initial + na::vector![0., 40.]).is_some_and(|w| w != ruler));
    let delta = na::vector![-36., -49.];
    ruler.begin_drag(initial);
    ruler.move_drag(delta);
    assert!((ruler.center() - initial - delta).norm() < 0.01);
    let center = ruler.center();
    let coord = |p: na::Vector2<f64>| {
        let pt = ruler
            .compute_point(&c, &gtk4::graphene::Point::new(p.x as f32, p.y as f32))
            .unwrap();
        (c.engine_ref().camera.transform().inverse()
            * na::point![f64::from(pt.x()), f64::from(pt.y())])
        .coords
    };
    let handle = na::vector![ruler.half() - 32., 0.];
    let mut previous = handle;
    for (degrees, side) in [(0_f64, 1.), (3., -1.), (90., 1.), (-27., -1.)] {
        let rot = na::Rotation2::new(degrees.to_radians());
        ruler.begin_drag(center + previous);
        ruler.move_drag(rot * handle - previous);
        previous = rot * handle;
        let edge = |x, y| coord(center + rot * na::vector![x, side * (38. + y)]);
        assert!(ruler.guide(&c, edge(0., 18.)).is_none());
        let width = window
            .engine_config()
            .read()
            .pens_config
            .brush_config
            .stroke_width();
        let reference = edge(0., 1.5 + 0.5 * width * c.engine_ref().camera.total_zoom());
        let normal = rot * na::Vector2::y();
        let path = [
            edge(-112., 13.),
            edge(-27., -5.),
            edge(2., 33.),
            edge(69., 2.),
            edge(109., 11.),
        ];
        for p in path {
            crate::ruler::prepare_stroke(&c, p);
            let (_, flags) = c.engine_mut().handle_pen_event(
                PenEvent::Down {
                    element: point(p.x, p.y),
                    modifier_keys: Default::default(),
                },
                None,
                Instant::now(),
            );
            window.handle_widget_flags(flags, &c);
        }
        let p = path[4];
        let (_, flags) = c.engine_mut().handle_pen_event(
            PenEvent::Up {
                element: point(p.x, p.y),
                modifier_keys: Default::default(),
            },
            None,
            Instant::now(),
        );
        window.handle_widget_flags(flags, &c);
        let snap = c.engine_ref().take_snapshot();
        let Stroke::BrushStroke(b) = snap.stroke_components.values().last().unwrap().as_ref()
        else {
            panic!("missing guided line")
        };
        let pts = b.path.clone().into_elements();
        assert!(pts.len() >= 3);
        assert!(
            pts.iter()
                .all(|e| (e.pos - reference).dot(&normal).abs() < 0.001),
            "{degrees}°: {pts:?}"
        );
    }
    wait(320);
    capture("lineal", window.upcast_ref());
    prefs.imp().show_ruler_row.set_active(false);
    assert!(!ruler.is_visible());
    prefs.imp().show_ruler_row.set_active(true);
    assert!(ruler.guide(&c, coord(center)).is_none());
    check_nodes_and_gutter(window);
    wait(220);
    capture("ecken", window.upcast_ref());
}

fn check_nodes_and_gutter(window: &RnAppWindow) {
    use gtk4::{glib, subclass::prelude::ObjectSubclassIsExt};
    use rnote_compose::{
        Shape,
        shapes::{Line, Rectangle},
    };
    use rnote_engine::strokes::ShapeStroke;
    let wrapper = window.new_canvas_wrapper();
    window.append_wrapper_new_tab(&wrapper);
    glib::MainContext::default()
        .block_on(glib::timeout_future(std::time::Duration::from_millis(220)));
    let c = wrapper.canvas();
    let picker = window.overlays().penpicker();
    picker.imp().brush_toggle.emit_clicked();
    let send = |x: f64, y: f64, down: bool| {
        let element = point(x, y);
        let event = if down {
            PenEvent::Down {
                element,
                modifier_keys: Default::default(),
            }
        } else {
            PenEvent::Up {
                element,
                modifier_keys: Default::default(),
            }
        };
        let (_, flags) = c.engine_mut().handle_pen_event(event, None, Instant::now());
        let dirty = flags.store_modified;
        window.handle_widget_flags(flags, &c);
        dirty
    };
    let tap = |x, y| {
        send(x, y, true);
        send(x, y, false);
    };
    let drag = |x, y, u, v| {
        send(x, y, true);
        send(u, v, true);
        assert!(send(u, v, false), "missing edit {x},{y} -> {u},{v}");
    };
    use rnote_engine::document::Layout;
    let settings = window.sidebar().settings_panel();
    settings.set_document_layout(&Layout::FixedSize);
    assert_eq!(c.engine_ref().document.config.layout, Layout::FixedSize);
    send(-77., 45., true);
    send(-53., 45., false);
    assert!(c.engine_ref().take_snapshot().stroke_components.is_empty());
    let _ = c.engine_mut().doc_add_page_fixed_size();
    let height = c.engine_ref().document.height;
    settings.set_document_layout(&Layout::FixedWithMargin);
    assert_eq!(
        c.engine_ref().document.config.layout,
        Layout::FixedWithMargin
    );
    assert_eq!(c.engine_ref().document.height, height);
    let width = c.engine_ref().document.width;
    for x in [-77., -55., -32., 0., 60., 105.] {
        send(x, 45., true);
    }
    send(105., 45., false);
    assert_eq!(c.engine_ref().document.width, width);
    let _ = c.engine_mut().camera.zoom_temporarily_to(3.);
    assert!(c.engine_ref().camera_surface_mins_maxs().0.x < -230.);
    let _ = c.engine_mut().camera.zoom_temporarily_to(1.);
    settings.set_document_layout(&Layout::FixedSize);
    assert_eq!(c.engine_ref().document.height, height);
    assert_eq!(c.engine_ref().take_snapshot().stroke_components.len(), 1);
    settings.set_document_layout(&Layout::FixedWithMargin);
    let insert = |shape: Shape, pos: na::Vector2<f64>| {
        let mut style = Style::default();
        style.set_stroke_width(4.);
        let stroke = Arc::new(Stroke::ShapeStroke(ShapeStroke::new(shape, style)));
        let flags = c.engine_mut().insert_stroke_content(
            StrokeContent::default().with_strokes(vec![stroke]),
            pos,
            ImageSizeOption::RespectOriginalSize,
        );
        window.handle_widget_flags(flags, &c);
        let flags = c.engine_mut().deselect_all_strokes();
        window.handle_widget_flags(flags, &c);
    };
    insert(
        Shape::Line(Line::new(na::vector![0., 0.], na::vector![180., 0.])),
        na::vector![118., 108.],
    );
    insert(
        Shape::Rectangle(Rectangle::from_corners(
            na::vector![0., 0.],
            na::vector![160., 160.],
        )),
        na::vector![118., 208.],
    );
    window
        .engine_config()
        .write()
        .pens_config
        .selector_config
        .style = SelectorStyle::Polygon;
    let selected = || {
        c.engine_ref()
            .extract_selection_content()
            .expect("selected geometry")
            .strokes[0]
            .clone()
    };
    tap(210., 110.);
    assert!(
        matches!(selected().as_ref(),Stroke::ShapeStroke(s) if matches!(s.shape,Shape::Line(_)))
    );
    drag(300., 110., 345., 155.);
    let edited = selected();
    let Stroke::ShapeStroke(s) = edited.as_ref() else {
        panic!()
    };
    let Shape::Line(line) = &s.shape else {
        panic!()
    };
    assert!(
        (line.end - na::vector![345., 155.]).norm() < 0.1
            && (line.start - na::vector![120., 110.]).norm() < 0.1,
        "{line:?}"
    );
    tap(120., 265.);
    drag(120., 210., 95., 184.);
    let edited = selected();
    let Stroke::ShapeStroke(s) = edited.as_ref() else {
        panic!()
    };
    let Shape::Polygon(p) = &s.shape else {
        panic!()
    };
    assert!((p.start - na::vector![95., 184.]).norm() < 0.1);
    assert!((p.path[0] - na::vector![120., 370.]).norm() < 0.1);
    let flags = c.engine_mut().undo(Instant::now());
    window.handle_widget_flags(flags, &c);
    assert!(c.engine_ref().take_snapshot().stroke_components.values().any(|s| matches!(s.as_ref(),Stroke::ShapeStroke(s) if matches!(s.shape, Shape::Rectangle(_)))));
    let flags = c.engine_mut().deselect_all_strokes();
    window.handle_widget_flags(flags, &c);
    tap(120., 268.);
    drag(200., 210., 260., 210.);
    let bytes =
        futures::executor::block_on(c.engine_ref().save_as_rnote_bytes("Rand.rnote".into()))
            .unwrap()
            .unwrap();
    let restored =
        futures::executor::block_on(EngineSnapshot::load_from_rnote_bytes(bytes)).unwrap();
    assert_eq!(restored.document.config.layout, Layout::FixedWithMargin);
    let raw = serde_json::to_value(&restored.document.config).unwrap();
    assert_eq!(raw["layout"], "fixed_size");
    assert_eq!(raw["writable_margin"], true);
    assert_eq!(restored.stroke_components.len(), 3);
    assert!(restored.stroke_components.values().any(|s|matches!(s.as_ref(),Stroke::ShapeStroke(s) if matches!(&s.shape,Shape::Line(l) if (l.end.y-155.).abs()<0.1))));
    assert!(
        restored
            .stroke_components
            .values()
            .any(|s| matches!(s.as_ref(),Stroke::BrushStroke(b) if b.path.start.pos.x < -70.))
    );
    assert!(restored.stroke_components.values().any(|s|matches!(s.as_ref(),Stroke::ShapeStroke(s) if matches!(&s.shape,Shape::Polygon(p) if (p.start.x-180.).abs()<0.1 && (p.path[2].x-340.).abs()<0.1 && (p.path[0].x-120.).abs()<0.1 && (p.path[1].x-280.).abs()<0.1))));
}

fn check_direct_nodes(window: &RnAppWindow) {
    use gtk4::{glib, graphene, subclass::prelude::ObjectSubclassIsExt};
    use rnote_compose::Shape;
    use rnote_engine::pens::{Pen, PenMode};
    let wait = |ms| {
        glib::MainContext::default()
            .block_on(glib::timeout_future(std::time::Duration::from_millis(ms)))
    };
    let c = window.active_tab_canvas().unwrap();
    // The previous test leaves a parallelogram with the top-left grip selected.
    let a = na::vector![180., 210.];
    let corner = || {
        c.engine_ref()
            .take_snapshot()
            .stroke_components
            .values()
            .find_map(|s| match s.as_ref() {
                Stroke::ShapeStroke(s) => match &s.shape {
                    Shape::Polygon(p) => Some(p.start),
                    _ => None,
                },
                _ => None,
            })
            .unwrap()
    };
    assert!((corner() - a).norm() < 0.1);
    let send_pen = |p: na::Vector2<f64>, up: bool| {
        let element = point(p.x, p.y);
        let event = if up {
            PenEvent::Up {
                element,
                modifier_keys: Default::default(),
            }
        } else {
            PenEvent::Down {
                element,
                modifier_keys: Default::default(),
            }
        };
        let (_, flags) = c
            .engine_mut()
            .handle_pen_event(event, Some(PenMode::Pen), Instant::now());
        window.handle_widget_flags(flags, &c);
    };
    let ink = || {
        c.engine_ref()
            .take_snapshot()
            .stroke_components
            .values()
            .filter(|s| matches!(s.as_ref(), Stroke::BrushStroke(_)))
            .count()
    };
    let before = ink();
    assert!(!c.engine_ref().nothing_selected());
    send_pen(a, false);
    send_pen(a + na::vector![12., -18.], false);
    send_pen(a + na::vector![27., -12.], true);
    assert_eq!(ink(), before + 1);
    assert!((corner() - a).norm() < 0.1);
    assert!(matches!(
        c.engine_mut().penholder.current_pen_ref(),
        Pen::Brush(_)
    ));
    assert!(c.engine_ref().nothing_selected());
    assert!(
        !c.engine_mut()
            .begin_node_drag(a + na::vector![78., 0.], true)
    );
    assert!(c.engine_mut().begin_node_drag(a, true));
    assert!(!c.engine_mut().end_node_drag(a).store_modified);
    let b = a + na::vector![40., 36.];
    assert!(c.engine_mut().begin_node_drag(a, true));
    assert!(c.engine_mut().update_node_drag(b));
    assert!(c.engine_mut().cancel_node_drag());
    assert!(!c.engine_mut().end_node_drag(b).store_modified);
    assert!((corner() - a).norm() < 0.1);
    let delta = na::vector![14., 0.] / c.engine_ref().camera.total_zoom();
    assert!(!c.engine_mut().begin_node_drag(a + delta, false));
    assert!(c.engine_mut().begin_node_drag(a + delta, true));
    assert!(c.engine_mut().update_node_drag(b + delta));
    let flags = c.engine_mut().end_node_drag(b + delta);
    assert!(flags.store_modified);
    window.handle_widget_flags(flags, &c);
    assert!((corner() - b).norm() < 0.1);
    let flags = c.engine_mut().undo(Instant::now());
    window.handle_widget_flags(flags, &c);
    assert!((corner() - a).norm() < 0.1);
    let flags = c.engine_mut().redo(Instant::now());
    window.handle_widget_flags(flags, &c);
    assert!((corner() - b).norm() < 0.1);
    assert!(c.engine_mut().begin_node_drag(b, false));
    let flags = c.engine_mut().end_node_drag(a);
    window.handle_widget_flags(flags, &c);
    assert!((corner() - a).norm() < 0.1);
    assert!(matches!(
        c.engine_mut().penholder.current_pen_ref(),
        Pen::Brush(_)
    ));
    send_pen(a, false);
    send_pen(a + na::vector![-27., -16.], false);
    send_pen(a + na::vector![-30., -18.], true);
    assert_eq!(ink(), before + 2);
    assert!((corner() - a).norm() < 0.1);

    // Ink that starts at a corner must not steal the next drag.
    assert!(c.engine_mut().begin_node_drag(a, false));
    let flags = c.engine_mut().end_node_drag(b);
    window.handle_widget_flags(flags, &c);
    assert!((corner() - b).norm() < 0.1);
    let flags = c.engine_mut().undo(Instant::now());
    window.handle_widget_flags(flags, &c);
    assert!((corner() - a).norm() < 0.1);
    // Optional real GTK gesture-path test inside a private nested compositor.
    if std::env::var_os("RNOTE_LAB_POINTER_TEST").is_none() {
        return;
    }
    assert_eq!(std::env::var("WAYLAND_DISPLAY").as_deref(), Ok("rnote-lab"));
    window.fullscreen();
    c.set_touch_drawing(false);
    wait(550);
    assert_eq!(window.width(), 1600);
    assert_eq!(window.height(), 1000);
    let picker = window.overlays().penpicker();
    picker.imp().brush_toggle.emit_clicked();
    wait(250);
    let simulate_screen = |kind: &str, u: graphene::Point, v: graphene::Point| {
        eprintln!("Testing {kind} {u:?} to {v:?}");
        let mut process = std::process::Command::new("python3")
            .arg("-B")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../bau/geraete10.py"
            ))
            .arg(kind)
            .args([u.x(), u.y(), v.x(), v.y()].map(|n| n.to_string()))
            .spawn()
            .unwrap();
        for _ in 0..200 {
            wait(50);
            if let Some(status) = process.try_wait().unwrap() {
                assert!(status.success());
                wait(350);
                return;
            }
        }
        let _ = process.kill();
        panic!("Input simulation timed out");
    };
    let simulate = |kind: &str, p: na::Vector2<f64>, target: na::Vector2<f64>| {
        let screen = |pt: na::Vector2<f64>| {
            let v = c.engine_ref().camera.transform() * na::Point2::from(pt);
            c.compute_point(window, &graphene::Point::new(v.x as f32, v.y as f32))
                .unwrap()
        };
        let (u, v) = (screen(p), screen(target));
        simulate_screen(kind, u, v);
    };
    let old_count = c.engine_ref().take_snapshot().stroke_components.len();
    simulate("mouse", a, b);
    assert!((corner() - b).norm() < 2., "mouse drag {:?}", corner());
    simulate("touch", b, a);
    assert!((corner() - a).norm() < 2., "touch drag {:?}", corner());
    let zoom = c.engine_ref().camera.total_zoom();
    simulate("pinch", a, b);
    assert!(
        (corner() - a).norm() < 2.,
        "pinch moved point {:?}",
        corner()
    );
    assert!(
        (zoom - c.engine_ref().camera.total_zoom()).abs() > 0.05,
        "pinch zoom"
    );
    // Also cover touch drawing being enabled, now with a zoomed document.
    c.set_touch_drawing(true);
    wait(150);
    simulate("touch", a, b);
    assert!(
        (corner() - b).norm() < 2.,
        "touch with drawing enabled {:?}",
        corner()
    );
    c.set_touch_drawing(false);
    wait(150);
    assert_eq!(
        c.engine_ref().take_snapshot().stroke_components.len(),
        old_count
    );
    let offset = c.engine_ref().camera.offset();
    simulate("touch", na::vector![395., 380.], na::vector![395., 310.]);
    assert!(
        (c.engine_ref().camera.offset() - offset).norm() > 10.,
        "pan away from handles"
    );
    assert!((corner() - b).norm() < 2.);
    assert_eq!(
        c.engine_ref().take_snapshot().stroke_components.len(),
        old_count
    );
    assert!(matches!(
        c.engine_mut().penholder.current_pen_ref(),
        Pen::Brush(_)
    ));

    // Reuse the ruler turned to -27 degrees by the scale/guide tests.
    picker.imp().ruler_toggle.emit_clicked();
    wait(300);
    let r = window.overlays().ruler();
    assert!(r.is_mapped());
    let top = na::vector![r.half() - 12., 0.];
    let tilted = na::Rotation2::new(-27_f64.to_radians()) * top;
    r.begin_drag(r.center() + tilted);
    r.move_drag(top - tilted);
    let center = na::vector![r.width() as f64 / 2., r.height() as f64 / 2.];
    r.begin_drag(r.center());
    r.move_drag(center - r.center());
    wait(150);
    let screen = |pt: na::Vector2<f64>| {
        r.compute_point(window, &graphene::Point::new(pt.x as f32, pt.y as f32))
            .unwrap()
    };
    let resize = |dy, start, end| {
        simulate_screen(
            "ruler",
            screen(center + na::vector![0., dy]),
            graphene::Point::new(start, end),
        )
    };
    let offset = c.engine_ref().camera.offset();
    let zoom = c.engine_ref().camera.total_zoom();
    let mm = r.mm();
    // Start near the bottom scale and stretch past both edges of the sheet.
    resize(30., 72., 355.);
    assert!((r.half() - center.x).abs() < 2., "ruler max: {}", r.half());
    assert!((r.center() - center).norm() < 1.);
    // The precise length follows the gap, independently of the page zoom.
    resize(0., 400., 100.);
    assert!(
        (r.half() - center.x * 0.25).abs() < 3.,
        "ruler quarter: {}",
        r.half()
    );
    resize(-29., 140., 44.);
    assert!((r.half() - 104.).abs() < 1., "ruler minimum: {}", r.half());
    // Start on a short ruler, with finger two already beyond its end.
    simulate_screen(
        "ruler-side",
        screen(center),
        graphene::Point::new(156., 312.),
    );
    assert!(
        (r.half() - 208.).abs() < 3.,
        "ruler repeated pinch: {}",
        r.half()
    );
    assert!((r.center() - center).norm() < 1.);
    let delta = na::vector![70., 62.];
    simulate_screen("touch", screen(center), screen(center + delta));
    assert!(
        (r.center() - center - delta).norm() < 2.,
        "ruler drag: {:?}",
        r.center()
    );
    assert!((r.mm() - mm).abs() < 0.001);
    assert!((c.engine_ref().camera.offset() - offset).norm() < 1.);
    assert!((c.engine_ref().camera.total_zoom() - zoom).abs() < 0.001);
    assert_eq!(
        c.engine_ref().take_snapshot().stroke_components.len(),
        old_count
    );
}

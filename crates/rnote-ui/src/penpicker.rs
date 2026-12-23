// Imports
use crate::RnAppWindow;
use gtk4::{
    Button, CompositeTemplate, TemplateChild, ToggleButton, Widget, glib, glib::clone, prelude::*,
    subclass::prelude::*,
};
use rnote_engine::pens::{
    PenStyle,
    pensconfig::{brushconfig::BrushStyle, toolsconfig::ToolStyle},
};
use std::cell::Cell;

pub(crate) fn lab_file(name: &str) -> anyhow::Result<std::path::PathBuf> {
    let path = if cfg!(test) {
        glib::user_config_dir().join(name)
    } else {
        let binary = std::env::current_exe()?;
        anyhow::ensure!(
            binary.file_name().and_then(|n| n.to_str()) == Some("Rnote-Labortest"),
            "Kein Labortest-Profil"
        );
        binary.with_file_name(name)
    };
    anyhow::ensure!(!path.is_symlink(), "Ungültiger Pfad für {name}");
    Ok(path)
}

mod imp {
    use super::*;

    #[derive(Default, Debug, CompositeTemplate)]
    #[template(resource = "/com/github/flxzt/rnote/ui/penpicker.ui")]
    pub(crate) struct RnPenPicker {
        #[template_child]
        pub(crate) brush_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) marker_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) laser_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) ruler_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) sticker_button: TemplateChild<gtk4::MenuButton>,
        pub(crate) syncing: Cell<bool>,
        pub(crate) last_brush: Cell<BrushStyle>,
        pub(crate) last_tool: Cell<ToolStyle>,
        #[template_child]
        pub(crate) shaper_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) typewriter_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) eraser_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) selector_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) tools_toggle: TemplateChild<ToggleButton>,
        #[template_child]
        pub(crate) undo_button: TemplateChild<Button>,
        #[template_child]
        pub(crate) redo_button: TemplateChild<Button>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RnPenPicker {
        const NAME: &'static str = "RnPenPicker";
        type Type = super::RnPenPicker;
        type ParentType = Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for RnPenPicker {
        fn dispose(&self) {
            self.dispose_template();
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for RnPenPicker {}
}

glib::wrapper! {
    pub(crate) struct RnPenPicker(ObjectSubclass<imp::RnPenPicker>)
        @extends Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for RnPenPicker {
    fn default() -> Self {
        Self::new()
    }
}

impl RnPenPicker {
    pub(crate) fn new() -> Self {
        glib::Object::new()
    }

    pub(crate) fn sync_brush(&self, style: BrushStyle) {
        let imp = self.imp();
        imp.syncing.set(true);
        if style == BrushStyle::Marker {
            imp.marker_toggle.set_active(true);
        } else {
            imp.last_brush.set(style);
            imp.brush_toggle.set_active(true);
        }
        imp.syncing.set(false);
    }

    pub(crate) fn shaper_toggle(&self) -> ToggleButton {
        self.imp().shaper_toggle.get()
    }

    pub(crate) fn typewriter_toggle(&self) -> ToggleButton {
        self.imp().typewriter_toggle.get()
    }

    pub(crate) fn eraser_toggle(&self) -> ToggleButton {
        self.imp().eraser_toggle.get()
    }

    pub(crate) fn selector_toggle(&self) -> ToggleButton {
        self.imp().selector_toggle.get()
    }

    pub(crate) fn sync_tool(&self, style: ToolStyle) {
        let imp = self.imp();
        imp.syncing.set(true);
        if style == ToolStyle::Laser {
            imp.laser_toggle.set_active(true);
        } else {
            imp.last_tool.set(style);
            imp.tools_toggle.set_active(true);
        }
        imp.syncing.set(false);
    }

    pub(crate) fn undo_button(&self) -> Button {
        self.imp().undo_button.get()
    }

    pub(crate) fn redo_button(&self) -> Button {
        self.imp().redo_button.get()
    }

    pub(crate) fn init(&self, appwindow: &RnAppWindow) {
        let imp = self.imp();

        crate::stickers::setup(&imp.sticker_button, appwindow);
        imp.ruler_toggle
            .bind_property("active", &appwindow.overlays().ruler(), "visible")
            .sync_create()
            .build();
        for (button, marker) in [(&imp.brush_toggle, false), (&imp.marker_toggle, true)] {
            button.connect_toggled(clone!(
                #[weak]
                appwindow,
                #[weak(rename_to=picker)]
                self,
                move |button| {
                    if button.is_active() && !picker.imp().syncing.get() {
                        let style = if marker {
                            BrushStyle::Marker
                        } else {
                            picker.imp().last_brush.get()
                        };
                        appwindow
                            .overlays()
                            .penssidebar()
                            .brush_page()
                            .set_brush_style(style);
                        appwindow.set_pen_style(PenStyle::Brush);
                    }
                }
            ));
        }

        imp.shaper_toggle.connect_toggled(clone!(
            #[weak]
            appwindow,
            move |shaper_toggle| {
                if shaper_toggle.is_active() {
                    appwindow.set_pen_style(PenStyle::Shaper);
                }
            }
        ));

        imp.typewriter_toggle.connect_toggled(clone!(
            #[weak]
            appwindow,
            move |typewriter_toggle| {
                if typewriter_toggle.is_active() {
                    appwindow.set_pen_style(PenStyle::Typewriter);
                }
            }
        ));

        imp.eraser_toggle.get().connect_toggled(clone!(
            #[weak]
            appwindow,
            move |eraser_toggle| {
                if eraser_toggle.is_active() {
                    appwindow.set_pen_style(PenStyle::Eraser);
                }
            }
        ));

        imp.selector_toggle.get().connect_toggled(clone!(
            #[weak]
            appwindow,
            move |selector_toggle| {
                if selector_toggle.is_active() {
                    appwindow.set_pen_style(PenStyle::Selector);
                }
            }
        ));

        for (button, laser) in [(&imp.tools_toggle, false), (&imp.laser_toggle, true)] {
            button.connect_toggled(clone!(
                #[weak]
                appwindow,
                #[weak(rename_to=picker)]
                self,
                move |button| {
                    if button.is_active() && !picker.imp().syncing.get() {
                        let style = if laser {
                            ToolStyle::Laser
                        } else {
                            picker.imp().last_tool.get()
                        };
                        appwindow
                            .overlays()
                            .penssidebar()
                            .tools_page()
                            .set_tool_style(style);
                        appwindow.set_pen_style(PenStyle::Tools);
                    }
                }
            ));
        }
    }
}

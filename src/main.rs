mod audio;
mod ui;

use audio::AudioManager;
use gtk::prelude::*;
use gtk::{gio, Application};
use gtk4 as gtk;
use gtk4_layer_shell::{Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

fn main() {
    // Use GTK's session-bus single-instance support instead of a shared PID file.
    let app = Application::builder()
        .application_id("com.waybar.audio-control")
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    let anchor = Rc::new(Cell::new(None));
    app.connect_command_line({
        let anchor = anchor.clone();
        move |app, command| {
            let args = command.arguments();
            anchor.set(ui::ModuleAnchor::parse(&args[1..]));
            app.activate();
            0
        }
    });

    // Only the primary instance should stay alive when all windows are hidden.
    let hold = RefCell::new(None);
    app.connect_startup(move |app| {
        hold.replace(Some(app.hold()));
    });

    let windows: Rc<RefCell<Option<(gtk::ApplicationWindow, gtk::ApplicationWindow)>>> =
        Rc::new(RefCell::new(None));

    app.connect_activate({
        let windows = windows.clone();
        move |app| {
            let anchor = anchor.take();
            if let Some((popup, backdrop)) = windows.borrow().as_ref() {
                if popup.is_visible() {
                    popup.hide();
                    backdrop.hide();
                } else {
                    show_popup(popup, backdrop, anchor);
                }
                return;
            }

            // First activation: build everything
            let audio = match AudioManager::connect() {
                Ok(manager) => Arc::new(Mutex::new(manager)),
                Err(e) => {
                    eprintln!("Failed to connect to PulseAudio: {:?}", e);
                    app.quit();
                    return;
                }
            };

            let popup = ui::build_ui(app, audio.clone());
            let backdrop = gtk::ApplicationWindow::builder()
                .application(app)
                .decorated(false)
                .build();

            // Fullscreen backdrop on Layer::Top that captures clicks outside the popup.
            // Uses rgba(0,0,0,0.02) to force GTK to commit a Wayland buffer
            // with non-zero alpha so Hyprland will forward input events.
            backdrop.init_layer_shell();
            backdrop.set_layer(Layer::Top);
            backdrop.set_keyboard_mode(gtk4_layer_shell::KeyboardMode::None);
            backdrop.set_anchor(gtk4_layer_shell::Edge::Top, true);
            backdrop.set_anchor(gtk4_layer_shell::Edge::Bottom, true);
            backdrop.set_anchor(gtk4_layer_shell::Edge::Left, true);
            backdrop.set_anchor(gtk4_layer_shell::Edge::Right, true);
            backdrop.add_css_class("backdrop-capture");

            // Filho vazio garante que o GTK faz layout e commita o buffer
            let empty = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            backdrop.set_child(Some(&empty));

            let gesture = gtk::GestureClick::new();
            gesture.connect_pressed({
                let popup = popup.clone();
                let backdrop = backdrop.clone();
                move |_, _, _, _| {
                    popup.hide();
                    backdrop.hide();
                }
            });
            backdrop.add_controller(gesture);

            popup.connect_close_request({
                let backdrop = backdrop.downgrade();
                move |popup| {
                    popup.hide();
                    if let Some(backdrop) = backdrop.upgrade() {
                        backdrop.hide();
                    }
                    glib::Propagation::Stop
                }
            });

            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed({
                let popup = popup.downgrade();
                move |_, key, _, _| {
                    if key == gdk4::Key::Escape {
                        if let Some(popup) = popup.upgrade() {
                            popup.close();
                        }
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
            });
            popup.add_controller(keys);

            show_popup(&popup, &backdrop, anchor);
            *windows.borrow_mut() = Some((popup, backdrop));
        }
    });

    app.run();
}

fn show_popup(
    popup: &gtk::ApplicationWindow,
    backdrop: &gtk::ApplicationWindow,
    anchor: Option<ui::ModuleAnchor>,
) {
    if let Some(anchor) = anchor {
        anchor.apply(popup, backdrop);
    }
    backdrop.present();
    popup.present();
}

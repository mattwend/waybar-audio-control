//! Wayland layer-shell host. GTK owns the surface, egui owns the entire popup UI.
use crate::ui::Popup;
use egui::{pos2, vec2, Event, Modifiers, PointerButton};
use egui_glow::{glow, Painter};
use gtk::{prelude::*, ApplicationWindow, Orientation};
use gtk4 as gtk;
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Instant};

pub fn setup_layer_shell(window: &ApplicationWindow) {
    window.init_layer_shell();
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(gtk4_layer_shell::KeyboardMode::OnDemand);
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Right, true);
    window.set_margin(Edge::Top, 6);
    window.set_margin(Edge::Right, 10);
}

#[derive(Clone, Copy)]
pub struct ModuleAnchor {
    cursor_x: i32,
    cursor_y: i32,
    icon_offset: i32,
}

impl ModuleAnchor {
    pub fn parse(args: &[std::ffi::OsString]) -> Option<Self> {
        let [percent, width, inset, cursor] = args else {
            return None;
        };
        let percent: i32 = percent.to_str()?.parse().ok()?;
        let width: i32 = width.to_str()?.parse().ok()?;
        let inset: i32 = inset.to_str()?.parse().ok()?;
        if !(0..=100).contains(&percent)
            || !(1..=1000).contains(&width)
            || !(0..width).contains(&inset)
        {
            return None;
        }
        let (x, y) = cursor.to_str()?.split_once(',')?;
        Some(Self {
            cursor_x: x.trim().parse().ok()?,
            cursor_y: y.trim().parse().ok()?,
            icon_offset: inset - (percent * width + 50) / 100,
        })
    }

    pub fn apply(self, window: &ApplicationWindow, backdrop: &ApplicationWindow) {
        let monitors = gtk::prelude::WidgetExt::display(window).monitors();
        for i in 0..monitors.n_items() {
            let Some(monitor) = monitors.item(i).and_downcast::<gtk::gdk::Monitor>() else {
                continue;
            };
            let area = monitor.geometry();
            let local_x = self.cursor_x.saturating_sub(area.x());
            let local_y = self.cursor_y.saturating_sub(area.y());
            if !(0..area.width()).contains(&local_x) || !(0..area.height()).contains(&local_y) {
                continue;
            }

            let width = window
                .child()
                .map_or(0, |child| child.measure(Orientation::Horizontal, -1).1);
            let left = (local_x + self.icon_offset).clamp(0, (area.width() - width - 8).max(0));
            window.set_monitor(&monitor);
            backdrop.set_monitor(&monitor);
            window.set_anchor(Edge::Right, false);
            window.set_anchor(Edge::Left, true);
            window.set_margin(Edge::Left, left);
            break;
        }
    }
}

pub fn apply_css(window: &ApplicationWindow) {
    let display = gtk::prelude::WidgetExt::display(window);
    let provider = gtk::CssProvider::new();
    provider.load_from_data(".backdrop-capture { background: rgba(0,0,0,0.02); }");

    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let path = glib::user_config_dir().join("waybar-audio-control/style.css");
    if path.is_file() {
        let user_provider = gtk::CssProvider::new();
        user_provider.connect_parsing_error({
            let path = path.clone();
            move |_, section, error| {
                eprintln!(
                    "{}:{}: {error}",
                    path.display(),
                    section.start_location().lines() + 1
                );
            }
        });
        user_provider.load_from_path(path);
        gtk::style_context_add_provider_for_display(
            &display,
            &user_provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
}

#[link(name = "EGL")]
extern "C" {
    fn eglGetProcAddress(name: *const std::ffi::c_char) -> *const std::ffi::c_void;
}

pub fn build_ui(app: &gtk::Application) -> ApplicationWindow {
    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(false)
        .build();
    window.add_css_class("audio-control-popup");
    setup_layer_shell(&window);
    apply_css(&window);
    let area = gtk::GLArea::builder()
        .width_request(360)
        .height_request(280)
        .focusable(true)
        .auto_render(false)
        .build();
    window.set_child(Some(&area));
    let ctx = egui::Context::default();
    let popup = Rc::new(RefCell::new(Popup::new(&ctx)));
    let weak = glib::SendWeakRef::from(area.downgrade());
    ctx.set_request_repaint_callback(move |request| {
        let weak = weak.clone();
        let wake = move || {
            if let Some(area) = weak.upgrade() {
                if area.is_mapped() {
                    area.queue_render();
                }
            }
        };
        if request.delay.is_zero() {
            glib::idle_add_once(wake);
        } else if request.delay.as_millis() < u32::MAX as u128 {
            glib::timeout_add_once(request.delay, wake);
        }
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    bind_input(&area, events.clone());
    area.connect_map({
        let popup = popup.clone();
        move |area| {
            area.grab_focus();
            popup.borrow_mut().refresh(true);
            area.queue_render();
        }
    });
    glib::timeout_add_seconds_local(2, {
        let area = area.downgrade();
        let popup = popup.clone();
        move || {
            let Some(area) = area.upgrade() else {
                return glib::ControlFlow::Break;
            };
            popup.borrow_mut().refresh(area.is_mapped());
            glib::ControlFlow::Continue
        }
    });
    let painter = Rc::new(RefCell::new(None::<Painter>));
    area.connect_unrealize({
        let painter = painter.clone();
        move |area| {
            area.make_current();
            if let Some(mut painter) = painter.borrow_mut().take() {
                painter.destroy();
            }
        }
    });
    let start = Instant::now();
    area.connect_render({
        let window = window.downgrade();
        move |area, _| {
            let mut slot = painter.borrow_mut();
            if slot.is_none() {
                // GTK has made the Wayland EGL context current for this render callback.
                let gl = unsafe {
                    glow::Context::from_loader_function_cstr(|name| {
                        eglGetProcAddress(name.as_ptr())
                    })
                };
                match Painter::new(Arc::new(gl), "", None, false) {
                    Ok(painter) => *slot = Some(painter),
                    Err(err) => {
                        eprintln!("Cannot initialize egui: {err}");
                        return glib::Propagation::Stop;
                    }
                }
            }
            let scale = area.scale_factor();
            let size = vec2(area.width() as f32, area.height() as f32);
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: events.take(),
                time: Some(start.elapsed().as_secs_f64()),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale as f32);
            let mut height = size.y;
            let mut close = false;
            let mut output = ctx.run_ui(input, |ui| {
                (height, close) = popup.borrow_mut().draw(ui);
            });
            let meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
            let pixels = [
                (area.width() * scale) as u32,
                (area.height() * scale) as u32,
            ];
            slot.as_mut().unwrap().paint_and_update_textures(
                pixels,
                output.pixels_per_point,
                &meshes,
                &mut output.textures_delta,
            );
            let height = (height.ceil() as i32).clamp(100, 640);
            if height != area.height_request() || close {
                let area = area.downgrade();
                let window = window.clone();
                glib::idle_add_local_once(move || {
                    if let Some(area) = area.upgrade() {
                        area.set_height_request(height);
                    }
                    if close {
                        if let Some(window) = window.upgrade() {
                            window.close();
                        }
                    }
                });
            }
            glib::Propagation::Stop
        }
    });
    window
}

fn bind_input(area: &gtk::GLArea, events: Rc<RefCell<Vec<Event>>>) {
    let area_ref = area.downgrade();
    let send = move |event| {
        events.borrow_mut().push(event);
        if let Some(area) = area_ref.upgrade() {
            area.queue_render();
        }
    };
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion({
        let send = send.clone();
        move |_, x, y| send(Event::PointerMoved(pos2(x as f32, y as f32)))
    });
    motion.connect_leave({
        let send = send.clone();
        move |_| send(Event::PointerGone)
    });
    area.add_controller(motion);
    let click = gtk::GestureClick::new();
    let button = {
        let send = send.clone();
        move |x: f64, y: f64, pressed| {
            send(Event::PointerButton {
                pos: pos2(x as f32, y as f32),
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            })
        }
    };
    click.connect_pressed({
        let button = button.clone();
        move |_, _, x, y| button(x, y, true)
    });
    click.connect_released(move |_, _, x, y| button(x, y, false));
    area.add_controller(click);
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.connect_scroll({
        let send = send.clone();
        move |_, _, delta| {
            send(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0., -delta as f32),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            });
            glib::Propagation::Stop
        }
    });
    area.add_controller(scroll);
    let keys = gtk::EventControllerKey::new();
    let key = move |key, state: gdk4::ModifierType, pressed| {
        let key = match key {
            gdk4::Key::Tab | gdk4::Key::ISO_Left_Tab => egui::Key::Tab,
            gdk4::Key::Return | gdk4::Key::KP_Enter => egui::Key::Enter,
            gdk4::Key::space => egui::Key::Space,
            gdk4::Key::Left => egui::Key::ArrowLeft,
            gdk4::Key::Right => egui::Key::ArrowRight,
            gdk4::Key::Up => egui::Key::ArrowUp,
            gdk4::Key::Down => egui::Key::ArrowDown,
            _ => return glib::Propagation::Proceed,
        };
        let modifiers = Modifiers {
            shift: state.contains(gdk4::ModifierType::SHIFT_MASK),
            ..Modifiers::NONE
        };
        send(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        });
        glib::Propagation::Stop
    };
    keys.connect_key_pressed({
        let key = key.clone();
        move |_, k, _, state| key(k, state, true)
    });
    keys.connect_key_released(move |_, k, _, state| {
        key(k, state, false);
    });
    area.add_controller(keys);
}

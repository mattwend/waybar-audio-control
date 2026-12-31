use crate::audio::{AudioDevice, AudioManager, AudioStream};
use gtk::prelude::*;
use gtk::{
    Application, ApplicationWindow, Box, Button, Image, Label, Orientation, Revealer,
    RevealerTransitionType, Scale, Separator, ToggleButton,
};
use gtk4 as gtk;
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

fn app_icon(app_name: &str) -> &'static str {
    let lower = app_name.to_lowercase();
    if lower.contains("firefox") {
        "\u{f269}" // nf-fa-firefox
    } else if lower.contains("chrome") || lower.contains("chromium") {
        "\u{f268}" // nf-fa-chrome
    } else if lower.contains("spotify") {
        "\u{f1bc}" // nf-fa-spotify
    } else if lower.contains("vlc") {
        "\u{f04b}" // nf-fa-play
    } else if lower.contains("mpv") {
        "\u{f04b}" // nf-fa-play
    } else if lower.contains("discord") {
        "\u{f392}" // nf-fa-discord
    } else if lower.contains("steam") {
        "\u{f1b6}" // nf-fa-steam
    } else if lower.contains("telegram") {
        "\u{f2c6}" // nf-fa-telegram
    } else if lower.contains("zoom") {
        "\u{f0c0}" // nf-fa-users
    } else if lower.contains("brave") {
        "\u{f268}" // nf-fa-chrome (similar)
    } else if lower.contains("obs") {
        "\u{f03d}" // nf-fa-video_camera
    } else if lower.contains("pulse") || lower.contains("audio") {
        "\u{f028}" // nf-fa-volume_up
    } else {
        "\u{f001}" // nf-fa-music
    }
}

fn build_css() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let theme_dir = format!("{}/.config/omarchy/current/theme", home);

    // Parse fg/bg from waybar.css — same source waybar uses.
    // We use private names (_fg, _bg) to avoid conflicts with GTK4 reserved color names.
    let fg = parse_color_from_file(&format!("{}/waybar.css", theme_dir), "foreground")
        .unwrap_or_else(|| "#cdd6f4".to_string());
    let bg = parse_color_from_file(&format!("{}/waybar.css", theme_dir), "background")
        .unwrap_or_else(|| "#1e1e2e".to_string());

    // accent is not in waybar.css; read it from colors.toml
    let accent = parse_color_from_file(&format!("{}/colors.toml", theme_dir), "accent")
        .unwrap_or_else(|| "#f5c2e7".to_string());

    format!(
        r#"
@define-color _fg {fg};
@define-color _bg {bg};
@define-color _accent {accent};
@define-color _surface alpha(@_fg, 0.08);
@define-color _surface_hover alpha(@_fg, 0.14);
@define-color _surface_disabled alpha(@_fg, 0.04);
@define-color _subtext alpha(@_fg, 0.55);

window {{
    background-color: @_bg;
    padding: 16px;
}}

.app-label {{
    color: @_fg;
    font-size: 14px;
    font-weight: 500;
    margin-bottom: 4px;
}}

.volume-label {{
    color: @_subtext;
    font-size: 12px;
    margin-bottom: 8px;
}}

.stream-icon {{
    font-size: 15px;
    margin-right: 8px;
    color: @_fg;
}}

.stream-app-label {{
    color: @_fg;
    font-size: 14px;
    font-weight: 500;
}}

.stream-volume-label {{
    color: @_subtext;
    font-size: 12px;
    min-width: 36px;
}}

.stream-output-toggle {{
    background: transparent;
    border-radius: 6px;
    color: @_subtext;
    min-width: 22px;
    min-height: 22px;
    padding: 0;
}}

.stream-output-toggle:hover,
.stream-output-toggle:checked {{
    background: @_surface_hover;
    color: @_fg;
}}

.stream-output-choice {{
    font-size: 13px;
}}

scale {{
    min-width: 200px;
    min-height: 6px;
    margin: 4px 0;
    margin-left: 0;
    padding-left: 0;
}}

scale slider {{
    background-color: @_accent;
    border-radius: 50%;
    min-width: 16px;
    min-height: 16px;
    border: none;
    box-shadow: none;
}}

scale trough {{
    background-color: @_surface;
    border-radius: 6px;
    min-height: 6px;
    border: none;
}}

scale highlight {{
    background-color: @_fg;
    border-radius: 6px;
}}

scale:disabled slider {{
    background-color: @_subtext;
}}

scale:disabled trough {{
    background-color: @_surface_disabled;
}}

scale:disabled highlight {{
    background-color: @_subtext;
}}

.section-title {{
    color: @_accent;
    font-size: 13px;
    font-weight: 600;
    margin-top: 12px;
    margin-bottom: 8px;
}}

.device-item {{
    color: @_subtext;
    padding: 8px 12px;
    margin: 2px;
    transition: background-color 0.2s ease;
}}

.device-item:hover {{
    background-color: @_surface_hover;
}}

.device-item.default {{
    background-color: @_surface;
    color: @_fg;
    
}}

.device-item.default:hover {{
    background-color: @_surface_hover;
}}

.device-icon {{
    font-size: 16px;
    margin-right: 8px;
}}

.device-label {{
    font-size: 13px;
    font-weight: 500;
}}

separator {{
    background-color: @_surface;
    min-height: 1px;
    margin: 12px 0;
}}

.container-box {{
    padding: 8px;
}}

.backdrop-capture {{
    background-color: rgba(0, 0, 0, 0.02);
    border-radius: 0;
    padding: 0;
}}

.settings-button {{
    background: @_surface;
    color: @_subtext;
    border: none;
    border-radius: 6px;
    padding: 6px 12px;
    font-size: 13px;
    margin-top: 4px;
}}

.settings-button:hover {{
    background: @_surface_hover;
    color: @_fg;
}}

.settings-button:disabled {{
    opacity: 0.5;
}}

.airplay-group,
.airplay-group label {{
    color: @_fg;
    font-size: 13px;
}}

.airplay-group check {{
    border-color: @_subtext;
}}

"#
    )
}

/// Parse a `key = "value"` (TOML) or `@define-color key value;` (CSS) line from a file.
fn parse_color_from_file(path: &str, key: &str) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    for line in content.lines() {
        // CSS: @define-color foreground #ffcead;
        if let Some(rest) = line.strip_prefix("@define-color") {
            let rest = rest.trim().trim_end_matches(';');
            if let Some((k, v)) = rest.split_once(char::is_whitespace) {
                if k.trim() == key {
                    return Some(v.trim().to_string());
                }
            }
        }
        // TOML: accent = "#7d82d9"
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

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
        let [percent, width, inset, cursor] = args else { return None };
        let percent: i32 = percent.to_str()?.parse().ok()?;
        let width: i32 = width.to_str()?.parse().ok()?;
        let inset: i32 = inset.to_str()?.parse().ok()?;
        if !(0..=100).contains(&percent) || !(1..=1000).contains(&width) || !(0..width).contains(&inset) {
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

            let width = window.child().map_or(0, |child| {
                child.measure(Orientation::Horizontal, -1).1
            });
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
    provider.load_from_data(&build_css());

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

pub fn build_ui(app: &Application, audio: Arc<Mutex<AudioManager>>) -> ApplicationWindow {
    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(false)
        .build();
    window.add_css_class("audio-control-popup");

    setup_layer_shell(&window);
    apply_css(&window);

    let main_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(0)
        .css_classes(vec!["container-box".to_string()])
        .build();

    let streams_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .build();
    streams_box.set_widget_name("streams-box");

    let sinks_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .build();
    sinks_box.set_widget_name("sinks-box");

    let sources_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .build();
    sources_box.set_widget_name("sources-box");

    let streams_title = Label::builder()
        .label("Applications")
        .css_classes(vec!["section-title".to_string()])
        .halign(gtk::Align::Start)
        .build();
    main_box.append(&streams_title);
    main_box.append(&streams_box);

    let separator1 = Separator::builder()
        .orientation(Orientation::Horizontal)
        .build();
    main_box.append(&separator1);

    let sinks_title = Label::builder()
        .label("Playback Devices")
        .css_classes(vec!["section-title".to_string()])
        .halign(gtk::Align::Start)
        .build();
    main_box.append(&sinks_title);
    main_box.append(&sinks_box);
    let airplay = AirplayPanel::new();
    main_box.append(&airplay.expander);

    let separator2 = Separator::builder()
        .orientation(Orientation::Horizontal)
        .build();
    main_box.append(&separator2);

    let sources_title = Label::builder()
        .label("Input Devices")
        .css_classes(vec!["section-title".to_string()])
        .halign(gtk::Align::Start)
        .build();
    main_box.append(&sources_title);
    main_box.append(&sources_box);

    let separator_settings = Separator::builder()
        .orientation(Orientation::Horizontal)
        .build();
    main_box.append(&separator_settings);

    let settings_button = Button::builder()
        .label("Settings")
        .css_classes(vec!["settings-button".to_string()])
        .build();
    settings_button.connect_clicked({
        let window = window.downgrade();
        move |_| {
            match std::process::Command::new("pavucontrol").spawn() {
                Ok(_) => {
                    if let Some(window) = window.upgrade() {
                        window.close();
                    }
                }
                Err(err) => eprintln!("Could not open pavucontrol: {err}"),
            }
        }
    });
    main_box.append(&settings_button);

    window.set_child(Some(&main_box));

    let mut stream_list = StreamList::new(streams_box, &window);
    let mut previous = None;
    let mut refresh = move || {
        // PipeWire lists a module before it has finished loading, and the request may
        // complete during these queries, so check for pending changes first.
        let airplay_pending = airplay.pending.get();
        let audio_guard = audio.lock().unwrap();
        let group = audio_guard.airplay_group();
        let streams = audio_guard.list_sink_inputs(group);
        let sinks = audio_guard.list_sinks();
        let sources = audio_guard.list_sources();
        drop(audio_guard);

        stream_list.update(&streams, &sinks, &audio);
        update_devices(&sinks_box, &sinks, audio.clone(), true);
        update_devices(&sources_box, &sources, audio.clone(), false);

        if airplay_pending {
            return;
        }
        let speakers: Vec<_> = sinks
            .iter()
            .filter(|s| s.is_airplay)
            .map(|s| (s.name.clone(), s.description.clone()))
            .collect();
        let state = (group, speakers);
        if airplay.stale.get() || previous.as_ref() != Some(&state) {
            airplay.rebuild(group, &state.1, audio.clone());
            previous = Some(state);
        }
    };
    refresh();
    glib::timeout_add_seconds_local(2, move || {
        refresh();
        glib::ControlFlow::Continue
    });

    window
}

/// State that must survive rebuilding the controls when the speakers or group change.
struct AirplayPanel {
    expander: gtk::Expander,
    controls: Box,
    error: Label,
    selected: RefCell<Vec<String>>,
    pending: Cell<bool>,
    stale: Cell<bool>,
}

impl AirplayPanel {
    fn new() -> Rc<Self> {
        let controls = Box::new(Orientation::Vertical, 4);
        let error = Label::builder()
            .label("AirPlay group change failed")
            .halign(gtk::Align::Start)
            .visible(false)
            .build();
        let content = Box::new(Orientation::Vertical, 4);
        content.append(&controls);
        content.append(&error);
        let expander = gtk::Expander::builder()
            .label("Group AirPlay speakers")
            .css_classes(vec!["airplay-group".to_string()])
            .child(&content)
            .build();
        Rc::new(Self {
            expander,
            controls,
            error,
            selected: RefCell::new(Vec::new()),
            pending: Cell::new(false),
            stale: Cell::new(true),
        })
    }

    fn rebuild(
        self: &Rc<Self>,
        group: Option<u32>,
        speakers: &[(String, String)],
        audio: Arc<Mutex<AudioManager>>,
    ) {
        self.stale.set(false);
        self.expander
            .set_visible(group.is_some() || speakers.len() >= 2);
        while let Some(child) = self.controls.first_child() {
            self.controls.remove(&child);
        }
        self.controls.set_sensitive(true);
        self.selected
            .borrow_mut()
            .retain(|name| speakers.iter().any(|(speaker, _)| speaker == name));

        let action = Button::builder()
            .label(if group.is_some() {
                "Remove AirPlay Group"
            } else {
                "Create AirPlay Group"
            })
            .css_classes(vec!["settings-button".to_string()])
            .build();
        if group.is_none() {
            action.set_sensitive(self.selected.borrow().len() >= 2);
            for (name, description) in speakers {
                let check = gtk::CheckButton::with_label(description);
                check.set_tooltip_text(Some(description));
                // Long speaker names should not widen the popup.
                if let Some(label) = check.last_child().and_downcast::<Label>() {
                    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    label.set_max_width_chars(24);
                }
                check.set_active(self.selected.borrow().contains(name));
                check.connect_toggled({
                    let panel = Rc::downgrade(self);
                    let name = name.clone();
                    let action = action.clone();
                    move |check| {
                        let Some(panel) = panel.upgrade() else { return };
                        let mut selected = panel.selected.borrow_mut();
                        selected.retain(|n| n != &name);
                        if check.is_active() {
                            selected.push(name.clone());
                        }
                        action.set_sensitive(selected.len() >= 2);
                    }
                });
                self.controls.append(&check);
            }
        }
        action.connect_clicked({
            let panel = Rc::downgrade(self);
            move |_| {
                let Some(panel) = panel.upgrade() else { return };
                panel.pending.set(true);
                panel.controls.set_sensitive(false);
                panel.error.set_visible(false);
                let done = {
                    let panel = Rc::downgrade(&panel);
                    move |ok: bool| {
                        let Some(panel) = panel.upgrade() else { return };
                        panel.pending.set(false);
                        panel.stale.set(true);
                        if !ok {
                            panel.error.set_visible(true);
                            panel.controls.set_sensitive(true);
                        }
                    }
                };
                let audio = audio.lock().unwrap();
                if let Some(module) = group {
                    audio.remove_airplay_group(module, done);
                } else {
                    audio.create_airplay_group(&panel.selected.borrow(), done);
                }
            }
        });
        self.controls.append(&action);
    }
}

struct StreamList {
    container: Box,
    placeholder: Label,
    rows: BTreeMap<String, StreamRow>,
    open_output: Rc<glib::WeakRef<ToggleButton>>,
    outputs: Vec<(u32, String)>,
}

impl StreamList {
    fn new(container: Box, window: &ApplicationWindow) -> Self {
        let placeholder = Label::builder()
            .label("No applications playing audio")
            .css_classes(vec!["volume-label".to_string()])
            .halign(gtk::Align::Start)
            .build();
        container.append(&placeholder);
        let open_output = Rc::new(glib::WeakRef::<ToggleButton>::new());
        window.connect_hide({
            let open_output = open_output.clone();
            move |_| {
                if let Some(button) = open_output.upgrade() {
                    button.set_active(false);
                }
            }
        });
        Self {
            container,
            placeholder,
            rows: BTreeMap::new(),
            open_output,
            outputs: Vec::new(),
        }
    }

    fn update(
        &mut self,
        streams: &[AudioStream],
        sinks: &[AudioDevice],
        audio: &Arc<Mutex<AudioManager>>,
    ) {
        let outputs: Vec<_> = sinks
            .iter()
            .map(|sink| (sink.index, sink.description.clone()))
            .collect();
        let outputs_changed = self.outputs != outputs;
        if outputs_changed {
            self.outputs = outputs;
        }

        // Group streams by app_name so each app gets one slider and output list.
        let mut groups: BTreeMap<String, Vec<&AudioStream>> = BTreeMap::new();
        for stream in streams {
            let key = if stream.app_name == "Unknown" {
                format!("Unknown\x1f{}", stream.index)
            } else {
                stream.app_name.clone()
            };
            groups.entry(key).or_default().push(stream);
        }
        self.rows.retain(|key, row| {
            let keep = groups.contains_key(key);
            if !keep {
                self.container.remove(&row.widget);
            } else if outputs_changed {
                row.set_outputs(&self.outputs, audio);
            }
            keep
        });
        self.placeholder.set_visible(groups.is_empty());

        for (key, streams) in groups {
            let row = self.rows.entry(key).or_insert_with(|| {
                let mut row = StreamRow::new(&streams[0].app_name, &self.open_output, audio);
                row.set_outputs(&self.outputs, audio);
                self.container.append(&row.widget);
                row
            });
            row.update(&streams, &self.outputs);
        }
    }
}

struct StreamRow {
    widget: Box,
    scale: Scale,
    volume_label: Label,
    output_button: ToggleButton,
    output_list: Box,
    output_choices: Vec<OutputChoice>,
    indices: Rc<RefCell<Vec<u32>>>,
}

struct OutputChoice {
    index: u32,
    button: Button,
    check: Image,
}

impl StreamRow {
    fn new(
        app_name: &str,
        open_output: &Rc<glib::WeakRef<ToggleButton>>,
        audio: &Arc<Mutex<AudioManager>>,
    ) -> Self {
        let widget = Box::new(Orientation::Vertical, 0);
        let controls = Box::new(Orientation::Horizontal, 4);
        let icon = Label::builder()
            .label(app_icon(app_name))
            .css_classes(vec!["stream-icon".to_string()])
            .build();
        let slider_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .valign(gtk::Align::Center)
            .build();
        let scale = Scale::builder()
            .orientation(Orientation::Horizontal)
            .adjustment(&gtk::Adjustment::new(0.0, 0.0, 100.0, 1.0, 10.0, 0.0))
            .hexpand(true)
            .draw_value(false)
            .build();
        let volume_label = Label::builder()
            .css_classes(vec!["stream-volume-label".to_string()])
            .halign(gtk::Align::End)
            .build();
        let output_button = ToggleButton::builder()
            .icon_name("pan-down-symbolic")
            .css_classes(vec!["flat".to_string(), "stream-output-toggle".to_string()])
            .valign(gtk::Align::Center)
            .build();
        output_button.update_property(&[gtk::accessible::Property::Label(&format!(
            "Playback output for {app_name}"
        ))]);
        let output_list = Box::builder()
            .orientation(Orientation::Vertical)
            .margin_start(24)
            .margin_top(2)
            .build();
        let fade = Revealer::builder()
            .transition_type(RevealerTransitionType::Crossfade)
            .transition_duration(160)
            .child(&output_list)
            .build();
        // Crossfade keeps its layout space even when hidden; collapse it with an outer revealer.
        let revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideDown)
            .transition_duration(160)
            .child(&fade)
            .build();
        output_button.connect_toggled({
            let revealer = revealer.clone();
            let open_output = open_output.clone();
            move |button| {
                let expanded = button.is_active();
                if expanded {
                    if let Some(previous) = open_output.upgrade() {
                        previous.set_active(false);
                    }
                    open_output.set(Some(button));
                } else if open_output.upgrade().as_ref() == Some(button) {
                    open_output.set(None);
                }
                button.set_icon_name(if expanded {
                    "pan-up-symbolic"
                } else {
                    "pan-down-symbolic"
                });
                revealer.set_reveal_child(expanded);
                fade.set_reveal_child(expanded);
            }
        });

        // Both controls use the latest stream IDs without rebuilding the row on refresh.
        let indices = Rc::new(RefCell::new(Vec::new()));
        scale.connect_change_value({
            let indices = indices.clone();
            let audio = audio.clone();
            let volume_label = volume_label.clone();
            move |_, _, value| {
                let value = value as u32;
                let audio = audio.lock().unwrap();
                for &index in indices.borrow().iter() {
                    audio.set_sink_input_volume(index, value);
                }
                volume_label.set_label(&format!("{value}%"));
                glib::Propagation::Proceed
            }
        });

        slider_row.append(&scale);
        slider_row.append(&volume_label);
        controls.append(&icon);
        controls.append(&slider_row);
        controls.append(&output_button);
        widget.append(&controls);
        widget.append(&revealer);
        Self {
            widget,
            scale,
            volume_label,
            output_button,
            output_list,
            output_choices: Vec::new(),
            indices,
        }
    }

    fn set_outputs(&mut self, outputs: &[(u32, String)], audio: &Arc<Mutex<AudioManager>>) {
        for choice in self.output_choices.drain(..) {
            self.output_list.remove(&choice.button);
        }
        if outputs.is_empty() {
            self.output_button.set_active(false);
        }
        self.output_button.set_sensitive(!outputs.is_empty());

        for (index, description) in outputs {
            let index = *index;
            let check = Image::from_icon_name("object-select-symbolic");
            check.set_opacity(0.0);
            let label = Label::builder()
                .label(description)
                .hexpand(true)
                .xalign(0.0)
                // Long device names should not widen the popup when the list opens.
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(18)
                .build();
            let content = Box::new(Orientation::Horizontal, 6);
            content.append(&check);
            content.append(&label);

            let button = Button::builder()
                .css_classes(vec![
                    "flat".to_string(),
                    "device-item".to_string(),
                    "stream-output-choice".to_string(),
                ])
                .tooltip_text(description)
                .child(&content)
                .build();
            button.update_property(&[gtk::accessible::Property::Label(description)]);
            button.connect_clicked({
                let output_button = self.output_button.downgrade();
                let indices = self.indices.clone();
                let audio = audio.clone();
                move |_| {
                    audio
                        .lock()
                        .unwrap()
                        .move_sink_inputs(&indices.borrow(), index);
                    if let Some(output_button) = output_button.upgrade() {
                        output_button.grab_focus();
                        output_button.set_active(false);
                    }
                }
            });
            self.output_list.append(&button);
            self.output_choices.push(OutputChoice {
                index,
                button,
                check,
            });
        }
    }

    fn update(&self, streams: &[&AudioStream], outputs: &[(u32, String)]) {
        *self.indices.borrow_mut() = streams.iter().map(|stream| stream.index).collect();
        let volume = streams
            .iter()
            .map(|stream| u64::from(stream.volume))
            .sum::<u64>()
            / streams.len() as u64;
        self.scale.set_value(volume as f64);
        self.volume_label.set_label(&format!("{volume}%"));

        let first = streams[0];
        let sink_index = streams
            .iter()
            .all(|stream| stream.sink_index == first.sink_index)
            .then_some(first.sink_index);
        // Refresh from the actual route, not from the last item clicked.
        for choice in &self.output_choices {
            let selected = Some(choice.index) == sink_index;
            if selected != choice.button.has_css_class("default") {
                if selected {
                    choice.check.set_opacity(1.0);
                    choice.button.add_css_class("default");
                    choice
                        .button
                        .update_property(&[gtk::accessible::Property::Description(
                            "Current output",
                        )]);
                } else {
                    choice.check.set_opacity(0.0);
                    choice.button.remove_css_class("default");
                    choice
                        .button
                        .reset_property(gtk::AccessibleProperty::Description);
                }
            }
        }
        let output = outputs
            .iter()
            .find_map(|(index, description)| {
                (Some(*index) == sink_index).then_some(description.as_str())
            })
            .unwrap_or(if sink_index.is_none() {
                "Multiple outputs"
            } else {
                "Unknown output"
            });
        self.output_button.set_tooltip_text(Some(&format!(
            "Playback output for {}: {output}",
            first.app_name
        )));
    }
}

fn update_devices(
    container: &Box,
    devices: &[AudioDevice],
    audio: Arc<Mutex<AudioManager>>,
    is_sink: bool,
) {
    let existing_indices: std::collections::HashSet<u32> =
        devices.iter().map(|d| d.index).collect();

    // Remove widgets for devices that disappeared and any stale placeholder
    let mut to_remove = Vec::new();
    let mut child = container.first_child();
    while let Some(widget) = child {
        let wname = widget.widget_name();
        if wname == "placeholder" {
            if !devices.is_empty() {
                to_remove.push(widget.clone());
            }
        } else if let Some(idx_str) = wname.strip_prefix("device-") {
            if let Ok(idx) = idx_str.parse::<u32>() {
                if !existing_indices.contains(&idx) {
                    to_remove.push(widget.clone());
                }
            }
        }
        child = widget.next_sibling();
    }
    for widget in to_remove {
        container.remove(&widget);
    }

    if devices.is_empty() {
        // Only add placeholder if not already there
        let has_placeholder = container
            .first_child()
            .map_or(false, |w| w.widget_name() == "placeholder");
        if !has_placeholder {
            let label = Label::builder()
                .label(if is_sink {
                    "No playback devices found"
                } else {
                    "No input devices found"
                })
                .css_classes(vec!["volume-label".to_string()])
                .halign(gtk::Align::Start)
                .build();
            label.set_widget_name("placeholder");
            container.append(&label);
        }
        return;
    }

    for device in devices.iter() {
        let widget_name = format!("device-{}", device.index);

        // Find existing widget for this device
        let mut existing = None;
        let mut child = container.first_child();
        while let Some(widget) = child {
            if widget.widget_name() == widget_name {
                existing = Some(widget.clone());
                break;
            }
            child = widget.next_sibling();
        }

        if let Some(widget) = existing {
            // Only update the default CSS class if it changed
            if let Some(item_box) = widget.downcast_ref::<Box>() {
                if device.is_default {
                    item_box.add_css_class("default");
                } else {
                    item_box.remove_css_class("default");
                }
            }
        } else {
            let mut css_classes = vec!["device-item".to_string()];
            if device.is_default {
                css_classes.push("default".to_string());
            }

            let item_box = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(0)
                .css_classes(css_classes)
                .build();
            item_box.set_widget_name(&widget_name);

            let icon = Label::builder()
                .label(if is_sink { "\u{f057f}" } else { "\u{f130}" })
                .css_classes(vec!["device-icon".to_string()])
                .build();

            let text = Label::builder()
                .label(&device.description)
                .css_classes(vec!["device-label".to_string()])
                .halign(gtk::Align::Start)
                .build();

            item_box.append(&icon);
            item_box.append(&text);

            let name = device.name.clone();
            let audio_clone = audio.clone();
            let container_clone = container.clone();
            let item_box_clone = item_box.clone();
            let gesture = gtk::GestureClick::new();
            gesture.connect_pressed(move |_, _, _, _| {
                // Optimistic update: reflect the change immediately without waiting for the timer
                let mut child = container_clone.first_child();
                while let Some(widget) = child {
                    if let Some(b) = widget.downcast_ref::<Box>() {
                        b.remove_css_class("default");
                    }
                    child = widget.next_sibling();
                }
                item_box_clone.add_css_class("default");

                let audio = audio_clone.lock().unwrap();
                if is_sink {
                    audio.set_default_sink(&name);
                } else {
                    audio.set_default_source(&name);
                }
            });
            item_box.add_controller(gesture);

            container.append(&item_box);
        }
    }
}

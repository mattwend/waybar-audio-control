use crate::audio::{self, Update};
use crate::routing::{Command, Device, Selection, Target, View};
use egui::{vec2, Button, Color32, RichText, Ui};
use std::{
    collections::VecDeque,
    sync::mpsc::{Receiver, Sender},
};

#[derive(Clone, Copy)]
struct Ink {
    canvas: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    line: Color32,
    tint: Color32,
}

fn color(contents: &str, key: &str) -> Option<Color32> {
    contents.lines().find_map(|line| {
        let line = line.trim();
        let (name, value) = if let Some(css) = line.strip_prefix("@define-color ") {
            css.trim().split_once(char::is_whitespace)?
        } else {
            line.split_once('=')?
        };
        if name.trim() != key {
            return None;
        }
        Color32::from_hex(value.trim().trim_end_matches(';').trim_matches('"')).ok()
    })
}

impl Ink {
    fn install(ctx: &egui::Context) -> Self {
        let theme = glib::user_config_dir().join("omarchy/current/theme");
        let css = std::fs::read_to_string(theme.join("waybar.css")).unwrap_or_default();
        let toml = std::fs::read_to_string(theme.join("colors.toml")).unwrap_or_default();
        let canvas = color(&css, "background").unwrap_or(Color32::from_rgb(24, 25, 33));
        let text = color(&css, "foreground").unwrap_or(Color32::from_rgb(240, 240, 247));
        let accent = color(&toml, "accent").unwrap_or(Color32::from_rgb(176, 162, 255));
        let ink = Self {
            canvas,
            text,
            accent,
            muted: canvas.lerp_to_gamma(text, 0.68),
            line: canvas.lerp_to_gamma(text, 0.14),
            tint: canvas.lerp_to_gamma(accent, 0.17),
        };
        ctx.all_styles_mut(|style| {
            for (kind, size) in [
                (egui::TextStyle::Body, 14.),
                (egui::TextStyle::Button, 14.),
                (egui::TextStyle::Small, 12.),
            ] {
                style
                    .text_styles
                    .insert(kind, egui::FontId::proportional(size));
            }
            style.spacing.item_spacing = vec2(8., 4.);
            style.spacing.button_padding = vec2(10., 5.);
            let v = &mut style.visuals;
            v.panel_fill = ink.canvas;
            v.window_fill = ink.canvas;
            v.override_text_color = Some(ink.text);
            v.widgets.noninteractive.bg_stroke.color = ink.line;
            v.widgets.inactive.weak_bg_fill = canvas;
            v.widgets.inactive.bg_stroke = egui::Stroke::NONE;
            v.widgets.hovered.weak_bg_fill = ink.tint;
            v.widgets.hovered.bg_stroke = egui::Stroke::new(1., accent);
            v.widgets.active.weak_bg_fill = ink.tint;
            v.widgets.active.bg_stroke = egui::Stroke::new(1., accent);
            v.selection.bg_fill = ink.tint;
            v.selection.stroke.color = accent;
        });
        ink
    }
}

struct Notice {
    message: &'static str,
    failed: Option<Command>,
}

impl Notice {
    fn show(&self, ui: &mut Ui, view: Option<&View>, ink: Ink) -> Option<Command> {
        ui.colored_label(ui.visuals().warn_fg_color, self.message);
        // When combining isn't supported, don't trap someone on the first AirPlay speaker.
        let Command::Route(target, requested) = self.failed.as_ref()? else {
            return None;
        };
        let view = view?;
        let current = view.selected(target);
        if current.is_empty()
            || requested.len() != current.len() + 1
            || !current.is_subset(requested)
        {
            return None;
        }
        let name = requested.difference(&current).next()?;
        let device = view.outputs.iter().find(|d| d.name == *name && d.airplay)?;
        let label = match target {
            Target::Default => format!("Play only on {}", device.label),
            Target::App(app) => format!("Play {app} only on {}", device.label),
        };
        ui.button(RichText::new(label).color(ink.accent))
            .clicked()
            .then(|| Command::Route(target.clone(), Selection::from([name.clone()])))
    }
}

pub struct Popup {
    ink: Ink,
    view: Option<View>,
    commands: Sender<Command>,
    updates: Receiver<Update>,
    pending: VecDeque<Command>,
    expanded: Option<String>,
    error: Option<Notice>,
}

impl Popup {
    pub fn new(ctx: &egui::Context) -> Self {
        let (commands, updates) = audio::start(ctx.clone());
        Self {
            ink: Ink::install(ctx),
            view: None,
            commands,
            updates,
            pending: VecDeque::new(),
            expanded: None,
            error: None,
        }
    }

    pub fn refresh(&mut self, visible: bool) {
        self.receive();
        // Keep watching per-app destinations after dismissal until the last player closes.
        let watching = self
            .view
            .as_ref()
            .is_some_and(|view| view.groups.iter().any(|g| g.name != view.default));
        if (visible || watching) && self.pending.is_empty() {
            self.send(Command::Refresh);
        }
    }

    fn send(&mut self, command: Command) {
        if self.commands.send(command.clone()).is_ok() {
            self.pending.push_back(command);
        }
    }

    fn receive(&mut self) {
        while let Ok(update) = self.updates.try_recv() {
            let command = self.pending.pop_front();
            if update.error.is_some()
                || !matches!(command, Some(Command::Refresh))
                || self.view.is_none()
            {
                self.error = update.error.map(|message| Notice {
                    message,
                    failed: command,
                });
            }
            self.view = update.view;
        }
    }

    fn selection(&self, view: &View, target: &Target) -> Selection {
        self.pending
            .iter()
            .rev()
            .find_map(|cmd| match cmd {
                Command::Route(t, selection) if t == target => Some(selection.clone()),
                _ => None,
            })
            .unwrap_or_else(|| view.selected(target))
    }

    fn controls(&mut self, ui: &mut Ui) -> Option<Command> {
        let view = self.view.as_ref()?;
        let ink = self.ink;
        let mut action = None;
        section(ui, "Applications", ink);
        if view.apps.is_empty() {
            ui.label(RichText::new("Nothing playing").color(ink.muted));
        }
        for (app, streams) in &view.apps {
            let target = Target::App(app.clone());
            let selected = self.selection(view, &target);

            ui.push_id(app, |ui| {
                let expanded = self.expanded.as_ref() == Some(app);
                if app_header(ui, view, app, &selected, expanded, ink) {
                    self.expanded = (!expanded).then(|| app.clone());
                    ui.ctx().request_repaint();
                }
                let mut volume = self
                    .pending
                    .iter()
                    .rev()
                    .find_map(|cmd| match cmd {
                        Command::Volume(a, v) if a == app => Some(*v),
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        streams.iter().map(|s| s.volume).sum::<u32>() / streams.len() as u32
                    });
                ui.horizontal(|ui| {
                    ui.spacing_mut().slider_width = ui.available_width() - 48.;
                    ui.visuals_mut().selection.bg_fill = ink.accent;
                    ui.visuals_mut().widgets.inactive.bg_fill = ink.line;
                    let slider = egui::Slider::new(&mut volume, 0..=100)
                        .clamping(egui::SliderClamping::Edits)
                        .show_value(false)
                        .trailing_fill(true);
                    if ui.add(slider).changed() {
                        action = Some(Command::Volume(app.clone(), volume));
                    }
                    ui.label(RichText::new(format!("{volume}%")).small().color(ink.muted));
                });

                if expanded {
                    egui::Frame::new()
                        .inner_margin(6)
                        .corner_radius(10)
                        .stroke((1., ink.line))
                        .show(ui, |ui| {
                            if let Some(next) = picker(ui, view, &selected, ink) {
                                action = Some(Command::Route(target, next));
                            }
                        });
                }
            });
        }
        section(ui, "Playback devices", ink);
        let selected = self.selection(view, &Target::Default);
        if let Some(next) = picker(ui, view, &selected, ink) {
            action = Some(Command::Route(Target::Default, next));
        }
        section(ui, "Input devices", ink);
        let input = self
            .pending
            .iter()
            .rev()
            .find_map(|cmd| match cmd {
                Command::Input(name) => Some(name),
                _ => None,
            })
            .unwrap_or(&view.input);
        if view.sources.is_empty() {
            ui.label(RichText::new("No inputs available").color(ink.muted));
        }
        for d in &view.sources {
            if choice(ui, d, input == &d.name, ink) {
                action = Some(Command::Input(d.name.clone()));
            }
        }

        action
    }

    pub fn draw(&mut self, ui: &mut Ui) -> (f32, bool) {
        self.receive();
        let mut close = false;
        let mut action = None;
        let ink = self.ink;
        let frame = egui::Frame::new().fill(ink.canvas).inner_margin(14);
        let panel = egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Sound").size(21.).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(RichText::new("Settings").color(ink.accent))
                                .clicked()
                            {
                                match std::process::Command::new("pavucontrol").spawn() {
                                    Ok(_) => close = true,
                                    Err(_) => {
                                        self.error = Some(Notice {
                                            message: "Install pavucontrol to open sound settings.",
                                            failed: None,
                                        })
                                    }
                                }
                            }
                        });
                    });
                    if let Some(error) = &self.error {
                        action = error.show(ui, self.view.as_ref(), ink);
                    }
                    action = self.controls(ui).or(action.take());
                    if self.view.is_none() && self.error.is_none() {
                        ui.label("Connecting to audio…");
                    }
                })
        });
        if let Some(command) = action {
            self.error = None;
            self.send(command);
            ui.ctx().request_repaint();
        }
        (panel.inner.content_size.y + 28., close)
    }
}

fn app_header(
    ui: &mut Ui,
    view: &View,
    app: &str,
    selected: &Selection,
    expanded: bool,
    ink: Ink,
) -> bool {
    let labels: Vec<_> = view
        .outputs
        .iter()
        .filter(|d| selected.contains(&d.name))
        .map(|d| d.label.as_str())
        .collect();
    let output = match labels.as_slice() {
        [] => "Multiple outputs".into(),
        [name] => name.to_string(),
        _ => format!("{} speakers", labels.len()),
    };
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width() * 0.39, 26.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.add(egui::Label::new(app).truncate());
            },
        );
        let arrow = egui::IdSalt::new("arrow");
        let button = Button::new(RichText::new(output).color(ink.accent))
            .min_size(vec2(ui.available_width(), 26.))
            .truncate()
            .right_text(egui::Atom::custom(arrow, [14., 14.]))
            .selected(expanded)
            .atom_ui(ui);
        if let Some(rect) = button.rect(arrow) {
            let middle = rect.center();
            let y = if expanded { -2. } else { 2. };
            for x in [-4., 4.] {
                ui.painter().line_segment(
                    [middle + vec2(x, -y), middle + vec2(0., y)],
                    (1.6, ink.accent),
                );
            }
        }
        button
            .response
            .on_hover_text(format!("Output for {app}: {}", labels.join(", ")))
            .clicked()
    })
    .inner
}

fn section(ui: &mut Ui, title: &str, ink: Ink) {
    ui.add_space(5.);
    ui.separator();
    ui.add_space(3.);
    ui.label(RichText::new(title).color(ink.muted).size(13.).strong());
}

fn picker(ui: &mut Ui, view: &View, selected: &Selection, ink: Ink) -> Option<Selection> {
    let mut next = None;
    if view.outputs.is_empty() {
        ui.label(RichText::new("No outputs available").color(ink.muted));
    }
    for airplay in [false, true] {
        let devices = view.outputs.iter().filter(|d| d.airplay == airplay);
        let count = devices.clone().count();
        if airplay && count > 0 {
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.label(RichText::new("AirPlay").strong());
                if count > 1 {
                    ui.label(RichText::new("Choose one or more").small().color(ink.muted));
                }
            });
        }
        for d in devices {
            if choice(ui, d, selected.contains(&d.name), ink) {
                let selection = view.toggle(selected, d);
                if selection != *selected {
                    next = Some(selection);
                }
            }
        }
    }
    next
}

fn choice(ui: &mut Ui, device: &Device, selected: bool, ink: Ink) -> bool {
    let mark = egui::IdSalt::new("selection");
    let button = Button::new(&device.label)
        .min_size(vec2(ui.available_width(), 30.))
        .truncate()
        .selected(selected)
        .corner_radius(7)
        .right_text(egui::Atom::custom(mark, [16., 16.]))
        .atom_ui(ui);
    if let Some(rect) = button.rect(mark) {
        let center = rect.center();
        let painter = ui.painter();
        if selected {
            painter.circle_filled(center, 8., ink.accent);
            let bend = center + vec2(-1., 3.);
            let stroke = (1.8, ink.canvas);
            painter.line_segment([center + vec2(-4., 0.), bend], stroke);
            painter.line_segment([bend, center + vec2(4., -3.)], stroke);
        } else if device.airplay {
            painter.rect_stroke(
                rect.shrink(1.),
                4,
                (1.4, ink.muted),
                egui::StrokeKind::Inside,
            );
        } else {
            painter.circle_stroke(center, 6.5, (1.4, ink.muted));
        }
    }
    button.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routing::Stream;
    use egui::{Event, Pos2};
    use std::sync::mpsc;

    // Locate the actual painted label rather than hard-coding theme-dependent coordinates.
    fn click(ctx: &egui::Context, popup: &mut Popup, label: &str) {
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(360., 640.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    popup.draw(ui);
                },
            );
            output.textures_delta.clear();
            output
        };
        let output = frame(vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"));
        frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(vec![Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }

    #[test]
    fn rapid_room_clicks_are_scoped_to_the_open_picker_and_failed_changes_revert() {
        let ctx = egui::Context::default();
        let (commands, rx) = mpsc::channel();
        let (tx, updates) = mpsc::channel();
        let mut view = View {
            default: "Local".into(),
            ..View::default()
        };
        for label in ["Local", "Kitchen", "Office", "Bedroom"] {
            view.outputs.push(Device {
                name: label.into(),
                label: label.into(),
                airplay: label != "Local",
            });
        }
        view.apps.insert(
            "Music".into(),
            vec![Stream {
                index: 1,
                output: "Kitchen".into(),
                channels: 2,
                volume: 60,
            }],
        );
        let mut popup = Popup {
            ink: Ink::install(&ctx),
            view: Some(view.clone()),
            commands,
            updates,
            pending: VecDeque::new(),
            expanded: None,
            error: None,
        };
        click(&ctx, &mut popup, "Kitchen");
        click(&ctx, &mut popup, "Office");
        let app = Target::App("Music".into());
        let both = Selection::from(["Kitchen".into(), "Office".into()]);
        assert!(matches!(rx.try_recv(), Ok(Command::Route(t,s)) if t == app && s == both));
        assert_eq!(popup.selection(&view, &app), both);
        assert_eq!(
            popup.selection(&view, &Target::Default),
            view.selected(&Target::Default)
        );
        tx.send(Update {
            view: Some(view.clone()),
            error: Some("Unavailable"),
        })
        .unwrap();
        popup.receive();
        assert_eq!(popup.selection(&view, &app), view.selected(&app));
        assert_eq!(popup.error.as_ref().unwrap().message, "Unavailable");
        click(&ctx, &mut popup, "Play Music only on Office");
        assert!(
            matches!(rx.try_recv(), Ok(Command::Route(t,s)) if t == app && s == Selection::from(["Office".into()]))
        );
        click(&ctx, &mut popup, "Office"); // Close the inline picker.
        assert_eq!(popup.expanded, None);
        click(&ctx, &mut popup, "Kitchen");
        click(&ctx, &mut popup, "Bedroom");
        let pair = Selection::from(["Kitchen".into(), "Bedroom".into()]);
        assert!(
            matches!(rx.try_recv(), Ok(Command::Route(Target::Default,s)) if s == Selection::from(["Kitchen".into()]))
        );
        assert!(matches!(rx.try_recv(), Ok(Command::Route(Target::Default,s)) if s == pair));
    }
}

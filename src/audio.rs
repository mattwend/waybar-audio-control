use libpulse_binding::{
    context::{Context, FlagSet},
    mainloop::standard::Mainloop,
    proplist::Proplist,
    volume::{ChannelVolumes, VolumeLinear},
};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

#[derive(Clone, Debug)]
pub struct AudioStream {
    pub index: u32,
    pub sink_index: u32,
    pub name: String,
    pub volume: u32,
    pub app_name: String,
}

#[derive(Clone, Debug)]
pub struct AudioDevice {
    pub index: u32,
    pub name: String,
    pub description: String,
    pub is_default: bool,
    pub is_airplay: bool,
}

const GROUP_NAME: &str = "waybar_airplay_group";
const COMBINE_MODULE: &str = "module-combine-sink";

fn is_airplay(name: &str, api: Option<&str>) -> bool {
    name != GROUP_NAME
        && (matches!(api, Some("raop" | "airplay"))
            || name.starts_with("raop_output.")
            || name.starts_with("raop_sink.")
            || name.starts_with("airplay_output."))
}

fn group_args(names: &[String]) -> Option<String> {
    // Sink names become both Pulse module arguments and a comma-separated list.
    let mut members = names.to_vec();
    members.sort();
    members.dedup();
    if members.len() < 2
        || members.iter().any(|name| {
            name.is_empty()
                || name == GROUP_NAME
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-:%".contains(&c))
        })
    {
        return None;
    }
    // PipeWire also accepts PulseAudio's `slaves` spelling.
    Some(format!(
        "sink_name={GROUP_NAME} slaves={}",
        members.join(",")
    ))
}

fn is_group_module(name: &str, args: &str) -> bool {
    name == COMBINE_MODULE
        && args
            .split_ascii_whitespace()
            .any(|arg| arg.strip_prefix("sink_name=") == Some(GROUP_NAME))
}

fn log_failure(action: &str, context: &Weak<RefCell<Context>>) {
    let reason = context
        .upgrade()
        .and_then(|context| context.borrow().errno().to_string())
        .unwrap_or_else(|| "unknown error".to_owned());
    eprintln!("Could not {action} AirPlay group: {reason}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_airplay_outputs_but_not_the_group() {
        assert!(is_airplay("raop_output.kitchen", None));
        assert!(is_airplay("raop_sink.office.local.192.168.1.3.7000", None));
        assert!(is_airplay("custom", Some("raop")));
        assert!(!is_airplay("alsa_output.local", None));
        assert!(!is_airplay(GROUP_NAME, Some("raop")));
    }

    #[test]
    fn combines_only_distinct_selected_outputs() {
        let args = group_args(&["b".into(), "a".into(), "a".into()]).unwrap();
        assert_eq!(args, "sink_name=waybar_airplay_group slaves=a,b");
        assert!(is_group_module(COMBINE_MODULE, &args));
        assert!(!is_group_module("module-null-sink", &args));
        assert!(!is_group_module(
            COMBINE_MODULE,
            "sink_name=waybar_airplay_group_other"
        ));
    }

    #[test]
    fn rejects_invalid_groups() {
        for name in ["a", "", GROUP_NAME, "b,c", "b sink_name=other"] {
            assert!(group_args(&["a".into(), name.into()]).is_none());
        }
    }
}

pub struct AudioManager {
    // Drop the context first: pending module operations use the mainloop during teardown.
    context: Rc<RefCell<Context>>,
    mainloop: Rc<RefCell<Mainloop>>,
}

impl AudioManager {
    pub fn connect() -> Result<Self, Box<dyn std::error::Error>> {
        let mut proplist = Proplist::new().ok_or("Failed to create proplist")?;
        let _ = proplist.set(
            libpulse_binding::proplist::properties::APPLICATION_NAME,
            b"audio-control",
        );

        let mainloop = Rc::new(RefCell::new(
            Mainloop::new().ok_or("Failed to create mainloop")?,
        ));

        let mainloop_ref = mainloop.borrow();
        let context = Rc::new(RefCell::new(
            Context::new_with_proplist(&*mainloop_ref, "audio-control", &proplist)
                .ok_or("Failed to create context")?,
        ));
        drop(mainloop_ref);

        context.borrow_mut().connect(None, FlagSet::NOFLAGS, None)?;

        loop {
            match mainloop.borrow_mut().iterate(false) {
                libpulse_binding::mainloop::standard::IterateResult::Success(_) => {}
                libpulse_binding::mainloop::standard::IterateResult::Quit(_) => {
                    break;
                }
                libpulse_binding::mainloop::standard::IterateResult::Err(e) => {
                    return Err(format!("Mainloop error: {:?}", e).into());
                }
            }

            if context.borrow().get_state() == libpulse_binding::context::State::Ready {
                break;
            }
        }

        Ok(Self { mainloop, context })
    }

    // Look up the server-side module, not just its sink: it survives popup restarts.
    pub fn airplay_group(&self) -> Option<u32> {
        let group = Rc::new(std::cell::Cell::new(None));
        let result = group.clone();
        let op = self
            .context
            .borrow()
            .introspect()
            .get_module_info_list(move |item| {
                if let libpulse_binding::callbacks::ListResult::Item(info) = item {
                    if is_group_module(
                        info.name.as_deref().unwrap_or_default(),
                        info.argument.as_deref().unwrap_or_default(),
                    ) {
                        result.set(Some(info.index));
                    }
                }
            });
        while op.get_state() == libpulse_binding::operation::State::Running {
            if !matches!(
                self.mainloop.borrow_mut().iterate(true),
                libpulse_binding::mainloop::standard::IterateResult::Success(_)
            ) {
                break;
            }
        }
        group.get()
    }

    pub fn create_airplay_group(&self, names: &[String], mut done: impl FnMut(bool) + 'static) {
        let Some(args) = group_args(names) else {
            eprintln!("Could not create AirPlay group: unsupported sink names {names:?}");
            done(false);
            return;
        };
        let context = Rc::downgrade(&self.context);
        self.context
            .borrow()
            .introspect()
            .load_module(COMBINE_MODULE, &args, move |index| {
                let ok = index != libpulse_binding::def::INVALID_INDEX;
                if !ok {
                    log_failure("create", &context);
                }
                done(ok);
            });
        self.flush();
    }

    pub fn remove_airplay_group(&self, module: u32, mut done: impl FnMut(bool) + 'static) {
        let context = Rc::downgrade(&self.context);
        self.context
            .borrow()
            .introspect()
            .unload_module(module, move |ok| {
                if !ok {
                    log_failure("remove", &context);
                }
                done(ok);
            });
        self.flush();
    }

    pub fn list_sink_inputs(&self, group: Option<u32>) -> Vec<AudioStream> {
        let streams = Rc::new(RefCell::new(Vec::new()));
        let streams_clone = streams.clone();
        let done = Rc::new(RefCell::new(false));
        let done_clone = done.clone();

        let introspector = self.context.borrow().introspect();

        introspector.get_sink_input_info_list(move |result| match result {
            libpulse_binding::callbacks::ListResult::Item(info) => {
                // The combine module's own forwarding streams are not applications.
                if group.is_some() && info.owner_module == group {
                    return;
                }
                let mut result_vec = streams_clone.borrow_mut();

                let volume_percent = if info.volume.len() > 0 {
                    let avg = info.volume.avg();
                    ((VolumeLinear::from(avg).0 as f32) * 100.0) as u32
                } else {
                    0
                };

                let app_name = info
                    .proplist
                    .get(libpulse_binding::proplist::properties::APPLICATION_NAME)
                    .and_then(|bytes| {
                        let bytes = bytes.strip_suffix(b"\0").unwrap_or(bytes);
                        std::str::from_utf8(bytes).ok()
                    })
                    .unwrap_or("Unknown")
                    .to_string();

                result_vec.push(AudioStream {
                    index: info.index,
                    sink_index: info.sink,
                    name: info
                        .name
                        .as_ref()
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                    volume: volume_percent,
                    app_name,
                });
            }
            libpulse_binding::callbacks::ListResult::End => {
                *done_clone.borrow_mut() = true;
            }
            libpulse_binding::callbacks::ListResult::Error => {
                *done_clone.borrow_mut() = true;
            }
        });

        loop {
            match self.mainloop.borrow_mut().iterate(false) {
                libpulse_binding::mainloop::standard::IterateResult::Success(_) => {}
                _ => break,
            }
            if *done.borrow() {
                break;
            }
        }

        let result = streams.borrow().clone();
        result
    }

    pub fn list_sinks(&self) -> Vec<AudioDevice> {
        let devices = Rc::new(RefCell::new(Vec::new()));
        let devices_clone = devices.clone();
        let default_name = Rc::new(RefCell::new(String::new()));
        let default_name_clone = default_name.clone();
        let sinks_done = Rc::new(RefCell::new(false));
        let sinks_done_clone = sinks_done.clone();
        let server_done = Rc::new(RefCell::new(false));
        let server_done_clone = server_done.clone();

        let introspector = self.context.borrow().introspect();

        introspector.get_sink_info_list(move |result| match result {
            libpulse_binding::callbacks::ListResult::Item(info) => {
                let mut result_vec = devices_clone.borrow_mut();
                result_vec.push(AudioDevice {
                    index: info.index,
                    name: info.name.as_deref().unwrap_or_default().to_owned(),
                    is_airplay: is_airplay(
                        info.name.as_deref().unwrap_or_default(),
                        info.proplist.get_str("device.api").as_deref(),
                    ),
                    description: if info.name.as_deref() == Some(GROUP_NAME) {
                        "AirPlay Group".to_owned()
                    } else {
                        info.description.as_deref().unwrap_or_default().to_owned()
                    },
                    is_default: false,
                });
            }
            libpulse_binding::callbacks::ListResult::End => {
                *sinks_done_clone.borrow_mut() = true;
            }
            libpulse_binding::callbacks::ListResult::Error => {
                *sinks_done_clone.borrow_mut() = true;
            }
        });

        let introspector2 = self.context.borrow().introspect();
        introspector2.get_server_info(move |info| {
            if let Some(name) = &info.default_sink_name {
                *default_name_clone.borrow_mut() = name.to_string();
            }
            *server_done_clone.borrow_mut() = true;
        });

        loop {
            match self.mainloop.borrow_mut().iterate(false) {
                libpulse_binding::mainloop::standard::IterateResult::Success(_) => {}
                _ => break,
            }
            if *sinks_done.borrow() && *server_done.borrow() {
                break;
            }
        }

        let mut result = devices.borrow().clone();
        let default = default_name.borrow().clone();
        for device in &mut result {
            if device.name == default {
                device.is_default = true;
            }
        }
        result
    }

    pub fn list_sources(&self) -> Vec<AudioDevice> {
        let devices = Rc::new(RefCell::new(Vec::new()));
        let devices_clone = devices.clone();
        let default_name = Rc::new(RefCell::new(String::new()));
        let default_name_clone = default_name.clone();
        let sources_done = Rc::new(RefCell::new(false));
        let sources_done_clone = sources_done.clone();
        let server_done = Rc::new(RefCell::new(false));
        let server_done_clone = server_done.clone();

        let introspector = self.context.borrow().introspect();

        introspector.get_source_info_list(move |result| match result {
            libpulse_binding::callbacks::ListResult::Item(info) => {
                // Skip monitor sources (virtual loopback of sink output, not real inputs)
                let name = info.name.as_deref().unwrap_or("");
                if name.ends_with(".monitor") {
                    return;
                }
                let mut result_vec = devices_clone.borrow_mut();
                result_vec.push(AudioDevice {
                    index: info.index,
                    name: name.to_string(),
                    is_airplay: false,
                    description: info
                        .description
                        .as_ref()
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                    is_default: false,
                });
            }
            libpulse_binding::callbacks::ListResult::End => {
                *sources_done_clone.borrow_mut() = true;
            }
            libpulse_binding::callbacks::ListResult::Error => {
                *sources_done_clone.borrow_mut() = true;
            }
        });

        let introspector2 = self.context.borrow().introspect();
        introspector2.get_server_info(move |info| {
            if let Some(name) = &info.default_source_name {
                *default_name_clone.borrow_mut() = name.to_string();
            }
            *server_done_clone.borrow_mut() = true;
        });

        loop {
            match self.mainloop.borrow_mut().iterate(false) {
                libpulse_binding::mainloop::standard::IterateResult::Success(_) => {}
                _ => break,
            }
            if *sources_done.borrow() && *server_done.borrow() {
                break;
            }
        }

        let mut result = devices.borrow().clone();
        let default = default_name.borrow().clone();
        for device in &mut result {
            if device.name == default {
                device.is_default = true;
            }
        }
        result
    }

    pub fn set_sink_input_volume(&self, index: u32, volume_percent: u32) {
        let volume_linear = (volume_percent as f64) / 100.0;
        let volume_pa: libpulse_binding::volume::Volume = VolumeLinear(volume_linear).into();
        let mut cvol = ChannelVolumes::default();
        cvol.set(2, volume_pa);

        let mut introspector = self.context.borrow().introspect();
        introspector.set_sink_input_volume(index, &cvol, None);

        self.iterate_until_complete();
    }

    pub fn move_sink_inputs(&self, indices: &[u32], sink_index: u32) {
        let context = self.context.borrow();
        if context.get_state() != libpulse_binding::context::State::Ready {
            eprintln!("Cannot move playback streams: PulseAudio is not connected");
            return;
        }
        let mut introspector = context.introspect();
        for &index in indices {
            introspector.move_sink_input_by_index(
                index,
                sink_index,
                Some(Box::new(move |success| {
                    if !success {
                        eprintln!("Could not move playback stream {index} to output {sink_index}");
                    }
                })),
            );
        }
        drop(context);
        self.flush();
    }

    pub fn set_default_sink(&self, name: &str) {
        self.context
            .borrow_mut()
            .set_default_sink(name, |_: bool| {});
        self.flush();
    }

    pub fn set_default_source(&self, name: &str) {
        self.context
            .borrow_mut()
            .set_default_source(name, |_: bool| {});
        self.flush();
    }

    // Flush a few iterations to send pending commands without blocking the GTK thread.
    fn flush(&self) {
        for _ in 0..5 {
            match self.mainloop.borrow_mut().iterate(false) {
                libpulse_binding::mainloop::standard::IterateResult::Success(_) => {}
                _ => break,
            }
        }
    }

    fn iterate_until_complete(&self) {
        for _ in 0..100 {
            match self.mainloop.borrow_mut().iterate(false) {
                libpulse_binding::mainloop::standard::IterateResult::Success(_) => {}
                _ => break,
            }
        }
    }
}

use crate::routing::{airplay, Command, Device, Group, Selection, Stream, Target, View, COMBINE};
use libpulse_binding::{
    callbacks::ListResult,
    context::{Context, FlagSet, State},
    def::INVALID_INDEX,
    mainloop::standard::{IterateResult, Mainloop},
    operation::{self, Operation},
    volume::{ChannelVolumes, VolumeLinear},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

type Result<T> = std::result::Result<T, &'static str>;
const DISCONNECTED: &str = "Audio server unavailable. Retrying…";
const ROUTE_FAILED: &str = "Couldn't switch output. Check that the speakers are available.";

pub struct Update {
    pub view: Option<View>,
    pub error: Option<&'static str>,
}

// Only the worker touches libpulse. Commands and their replies are ordered one-to-one,
// so the UI can preview additional clicks while the server is connecting speakers.
pub fn start(ctx: egui::Context) -> (Sender<Command>, Receiver<Update>) {
    let (commands, rx) = mpsc::channel();
    let (tx, updates) = mpsc::channel();
    thread::spawn(move || {
        let mut server = None;
        while let Ok(command) = rx.recv() {
            let mut error = None;
            let result = (|| {
                if server.is_none() {
                    server = Some(Server::connect()?);
                }
                let server = server.as_mut().unwrap();
                let mut view = server.snapshot()?;
                if !matches!(command, Command::Refresh) {
                    error = server.apply(&view, command).err();
                    view = server.snapshot()?;
                }
                if let Err(reason) = server.release_unused(&mut view) {
                    error.get_or_insert(reason);
                }
                Ok(view)
            })();
            let view = match result {
                Ok(view) => Some(view),
                Err(reason) => {
                    server = None;
                    error = Some(reason);
                    None
                }
            };
            if tx.send(Update { view, error }).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (commands, updates)
}

struct Server {
    // The context must be dropped before the mainloop.
    context: Context,
    mainloop: Mainloop,
}

impl Server {
    fn connect() -> Result<Self> {
        let mainloop = Mainloop::new().ok_or(DISCONNECTED)?;
        let mut context = Context::new(&mainloop, "audio-control").ok_or(DISCONNECTED)?;
        context
            .connect(None, FlagSet::NOFLAGS, None)
            .map_err(|_| DISCONNECTED)?;
        let mut server = Self { context, mainloop };
        while server.context.get_state() != State::Ready {
            server.step()?;
        }
        Ok(server)
    }

    fn step(&mut self) -> Result<()> {
        if !matches!(self.mainloop.iterate(true), IterateResult::Success(_))
            || matches!(self.context.get_state(), State::Failed | State::Terminated)
        {
            return Err(DISCONNECTED);
        }
        Ok(())
    }

    fn request<T, F: ?Sized>(
        &mut self,
        start: impl FnOnce(&mut Context, Rc<RefCell<Option<T>>>) -> Operation<F>,
    ) -> Result<T> {
        if self.context.get_state() != State::Ready {
            return Err(DISCONNECTED);
        }
        let reply = Rc::new(RefCell::new(None));
        let op = start(&mut self.context, reply.clone());
        while op.get_state() == operation::State::Running {
            self.step()?;
        }
        let result = reply.borrow_mut().take();
        result.ok_or(DISCONNECTED)
    }

    fn snapshot(&mut self) -> Result<View> {
        // libpulse's list operations all have distinct borrowed callback types.
        // Never treat a partial list as authoritative when deciding what to unload.
        macro_rules! list {
            ($method:ident, $info:ident => $item:expr) => {{
                self.request(|context, result| {
                    let mut items = Vec::new();
                    context.introspect().$method(move |event| match event {
                        ListResult::Item($info) => {
                            if let Some(item) = $item {
                                items.push(item);
                            }
                        }
                        ListResult::End => *result.borrow_mut() = Some(std::mem::take(&mut items)),
                        ListResult::Error => (),
                    })
                })?
            }};
        }
        let groups = list!(get_module_info_list, m => Group::parse(
            m.index,
            m.name.as_deref().unwrap_or_default(),
            m.argument.as_deref().unwrap_or_default(),
        ));
        let sinks = list!(get_sink_info_list, sink => {
            let name = sink.name.as_deref().unwrap_or_default();
            Some((sink.index, Device {
                name: name.into(),
                label: sink.description.as_deref().unwrap_or(name).into(),
                airplay: airplay(name, sink.proplist.get_str("device.api").as_deref()),
            }))
        });
        let names: HashMap<_, _> = sinks
            .iter()
            .map(|(index, sink)| (*index, sink.name.clone()))
            .collect();
        let outputs = sinks
            .into_iter()
            .map(|(_, sink)| sink)
            .filter(|sink| !groups.iter().any(|g| g.name == sink.name))
            .collect();
        let modules: Vec<_> = groups.iter().map(|g| g.module).collect();
        let streams = list!(get_sink_input_info_list, input => {
            // Never present the combine module's own forwarding streams as applications.
            if input.owner_module.is_some_and(|id| modules.contains(&id)) { None } else {
                let app = input.proplist.get_str("application.name").filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Unknown #{}", input.index));
                Some((app, Stream {
                    index: input.index,
                    output: names.get(&input.sink).cloned().unwrap_or_default(),
                    channels: input.volume.len(),
                    volume: (VolumeLinear::from(input.volume.avg()).0 * 100.).round() as u32,
                }))
            }
        });
        let sources = list!(get_source_info_list, source => {
            let name = source.name.as_deref().unwrap_or_default();
            (source.monitor_of_sink.is_none() && !name.ends_with(".monitor")).then(|| Device {
                name: name.into(),
                label: source.description.as_deref().unwrap_or(name).into(),
                airplay: false,
            })
        });
        let (default, input) = self.request(|context, result| {
            context.introspect().get_server_info(move |server| {
                *result.borrow_mut() = Some((
                    server
                        .default_sink_name
                        .as_deref()
                        .unwrap_or_default()
                        .to_owned(),
                    server
                        .default_source_name
                        .as_deref()
                        .unwrap_or_default()
                        .to_owned(),
                ));
            })
        })?;
        let mut view = View {
            groups,
            outputs,
            sources,
            default,
            input,
            ..View::default()
        };
        for (app, stream) in streams {
            view.apps.entry(app).or_default().push(stream);
        }
        Ok(view)
    }

    fn change(
        &mut self,
        start: impl FnOnce(&mut Context, Box<dyn FnMut(bool)>) -> Operation<dyn FnMut(bool)>,
        error: &'static str,
    ) -> Result<()> {
        self.request(|context, reply| {
            start(context, Box::new(move |ok| *reply.borrow_mut() = Some(ok)))
        })?
        .then_some(())
        .ok_or(error)
    }

    fn apply(&mut self, view: &View, command: Command) -> Result<()> {
        match command {
            Command::Refresh => Ok(()),
            Command::Input(name) => self.change(
                |c, done| c.set_default_source(&name, done),
                "Couldn't switch input.",
            ),
            Command::Volume(app, volume) => {
                for stream in view.apps.get(&app).into_iter().flatten() {
                    let mut levels = ChannelVolumes::default();
                    levels.set(stream.channels, VolumeLinear(volume as f64 / 100.).into());
                    self.change(
                        |c, done| {
                            c.introspect()
                                .set_sink_input_volume(stream.index, &levels, Some(done))
                        },
                        "Couldn't change volume.",
                    )?;
                }
                Ok(())
            }
            Command::Route(target, selection) => self.route(view, target, selection),
        }
    }

    // Check the server's actual default and all streams, not just the picker that changed.
    // An app can also finish playing or be rerouted outside the popup.
    fn release_unused(&mut self, view: &mut View) -> Result<()> {
        if view.default.is_empty() || view.apps.values().flatten().any(|s| s.output.is_empty()) {
            return Ok(());
        }
        let unused: Vec<_> = view
            .groups
            .iter()
            .filter(|g| !view.in_use(&g.name))
            .map(|g| g.module)
            .collect();
        for module in unused {
            self.change(
                |c, done| c.introspect().unload_module(module, done),
                "Couldn't release unused speakers.",
            )?;
            view.groups.retain(|g| g.module != module);
        }
        Ok(())
    }

    fn move_stream(&mut self, index: u32, name: &str) -> Result<()> {
        self.change(
            |c, done| {
                c.introspect()
                    .move_sink_input_by_name(index, name, Some(done))
            },
            ROUTE_FAILED,
        )
    }

    fn switch(&mut self, view: &View, target: &Target, name: &str) -> Result<()> {
        match target {
            Target::Default => self.change(|c, done| c.set_default_sink(name, done), ROUTE_FAILED),
            Target::App(app) => {
                let streams = view.apps.get(app).ok_or("Playback stopped.")?;
                for (i, stream) in streams.iter().enumerate() {
                    if stream.output != name {
                        if let Err(error) = self.move_stream(stream.index, name) {
                            for previous in &streams[..i] {
                                if previous.output != name {
                                    let _ = self.move_stream(previous.index, &previous.output);
                                }
                            }
                            return Err(error);
                        }
                    }
                }
                Ok(())
            }
        }
    }

    fn route(&mut self, before: &View, target: Target, selection: Selection) -> Result<()> {
        let (name, args) = before.destination(&selection).ok_or(ROUTE_FAILED)?;
        // Make before break: the previous destination stays live until the switch succeeds.
        if let Some(args) = args {
            let module = self.request(|context, reply| {
                context
                    .introspect()
                    .load_module(COMBINE, &args, move |index| {
                        *reply.borrow_mut() = Some(index);
                    })
            })?;
            if module == INVALID_INDEX {
                return Err("Couldn't play on these speakers together.");
            }
        }
        self.switch(before, &target, &name)?;
        // PipeWire may acknowledge before publishing the new default or stream links.
        for _ in 0..20 {
            if self.snapshot()?.selected(&target) == selection {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(25));
        }
        // The server accepted the command but didn't move the entire route.
        match &target {
            Target::Default => {
                let _ = self.switch(before, &target, &before.default);
            }
            Target::App(app) => {
                for stream in &before.apps[app] {
                    let _ = self.move_stream(stream.index, &stream.output);
                }
            }
        }
        Err(ROUTE_FAILED)
    }
}

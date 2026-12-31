use std::collections::{BTreeMap, BTreeSet};

pub const COMBINE: &str = "module-combine-sink";
const PREFIX: &str = "waybar_airplay_group";
pub type Selection = BTreeSet<String>;

#[derive(Clone, Debug)]
pub struct Group {
    pub module: u32,
    pub name: String,
    pub members: Selection,
}

fn managed_name(name: &str) -> bool {
    // Also recognize the single group created by earlier versions.
    name == PREFIX
        || name
            .strip_prefix(PREFIX)
            .and_then(|s| s.strip_prefix('_'))
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
}

pub fn airplay(name: &str, api: Option<&str>) -> bool {
    !managed_name(name)
        && (matches!(api, Some("raop" | "airplay"))
            || ["raop_output.", "raop_sink.", "airplay_output."]
                .iter()
                .any(|prefix| name.starts_with(prefix)))
}

impl Group {
    pub fn parse(module: u32, kind: &str, args: &str) -> Option<Self> {
        let arg = |key| {
            args.split_ascii_whitespace()
                .find_map(|s| s.strip_prefix(key))
        };
        let name = arg("sink_name=")?;
        if kind != COMBINE || !managed_name(name) {
            return None;
        }
        let members = arg("slaves=")?.split(',').map(String::from).collect();
        Some(Self {
            module,
            name: name.into(),
            members,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    pub label: String,
    pub airplay: bool,
}

#[derive(Clone, Debug)]
pub struct Stream {
    pub index: u32,
    pub output: String,
    pub channels: u8,
    pub volume: u32,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub groups: Vec<Group>,
    pub outputs: Vec<Device>,
    pub sources: Vec<Device>,
    pub apps: BTreeMap<String, Vec<Stream>>,
    pub default: String,
    pub input: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    Default,
    App(String),
}

#[derive(Clone, Debug)]
pub enum Command {
    Refresh,
    Route(Target, Selection),
    Input(String),
    Volume(String, u32),
}

impl View {
    pub fn selected(&self, target: &Target) -> Selection {
        let sink = match target {
            Target::Default => &self.default,
            Target::App(app) => {
                let Some(streams) = self.apps.get(app) else {
                    return Selection::new();
                };
                let Some(first) = streams.first() else {
                    return Selection::new();
                };
                if streams.iter().any(|s| s.output != first.output) {
                    return Selection::new();
                }
                &first.output
            }
        };
        let group = self.groups.iter().find(|g| g.name == *sink);
        self.outputs
            .iter()
            .filter(|d| group.map_or(d.name == *sink, |g| g.members.contains(&d.name)))
            .map(|d| d.name.clone())
            .collect()
    }

    pub fn toggle(&self, current: &Selection, device: &Device) -> Selection {
        if !device.airplay {
            return Selection::from([device.name.clone()]);
        }
        let mut next: Selection = self
            .outputs
            .iter()
            .filter(|d| d.airplay && current.contains(&d.name))
            .map(|d| d.name.clone())
            .collect();
        // There must always be a destination. To leave AirPlay, pick a local device.
        if !next.remove(&device.name) || next.is_empty() {
            next.insert(device.name.clone());
        }
        next
    }

    pub fn in_use(&self, name: &str) -> bool {
        self.default == name || self.apps.values().flatten().any(|s| s.output == name)
    }

    // Reuse a matching destination, never mutate one that another app may be playing on.
    pub fn destination(&self, selection: &Selection) -> Option<(String, Option<String>)> {
        if selection.is_empty()
            || !selection.iter().all(|name| {
                self.outputs
                    .iter()
                    .any(|d| d.name == *name && (selection.len() == 1 || d.airplay))
            })
        {
            return None;
        }
        if selection.len() == 1 {
            return Some((selection.first()?.clone(), None));
        }
        if let Some(group) = self.groups.iter().find(|g| g.members == *selection) {
            return Some((group.name.clone(), None));
        }
        // Names are interpolated into a Pulse module command and a comma-separated list.
        if selection.iter().any(|s| {
            s.is_empty()
                || !s
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-:%".contains(&c))
        }) {
            return None;
        }
        let name = (1..).map(|id| format!("{PREFIX}_{id}")).find(|name| {
            !self.groups.iter().any(|g| g.name == *name)
                && !self.outputs.iter().any(|d| d.name == *name)
        })?;
        let members = selection.iter().cloned().collect::<Vec<_>>().join(",");
        let args = format!("sink_name={name} slaves={members}");
        Some((name, Some(args)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View {
            outputs: ["Local", "Kitchen", "Office", "Bedroom"]
                .into_iter()
                .map(|name| Device {
                    name: name.into(),
                    label: name.into(),
                    airplay: name != "Local",
                })
                .collect(),
            default: "Local".into(),
            ..View::default()
        }
    }

    #[test]
    fn pick_add_remove_and_switch_back() {
        let v = view();
        let pick = |current: &Selection, i: usize| v.toggle(current, &v.outputs[i]);
        let local = v.selected(&Target::Default);
        let kitchen = pick(&local, 1);
        assert_eq!(v.destination(&kitchen), Some(("Kitchen".into(), None)));
        assert_eq!(pick(&kitchen, 1), kitchen);
        let both = pick(&kitchen, 2);
        assert_eq!(pick(&both, 1), Selection::from(["Office".into()]));
        assert_eq!(pick(&both, 0), local);
        let (_, args) = v.destination(&both).unwrap();
        assert_eq!(
            args.unwrap(),
            "sink_name=waybar_airplay_group_1 slaves=Kitchen,Office"
        );
    }

    #[test]
    fn independent_routes_can_share_a_destination_without_modifying_it() {
        let mut v = view();
        v.groups.push(
            Group::parse(
                5,
                COMBINE,
                "sink_name=waybar_airplay_group slaves=Office,Kitchen",
            )
            .unwrap(),
        );
        v.default = PREFIX.into();
        let app = Target::App("Music".into());
        v.apps.insert(
            "Music".into(),
            vec![Stream {
                index: 1,
                output: PREFIX.into(),
                channels: 2,
                volume: 40,
            }],
        );
        let both = v.selected(&app);
        assert_eq!(v.destination(&both), Some((PREFIX.into(), None)));
        let three = v.toggle(&both, &v.outputs[3]);
        let (name, args) = v.destination(&three).unwrap();
        v.groups
            .push(Group::parse(6, COMBINE, &args.unwrap()).unwrap());
        v.default = name;
        assert_eq!(v.selected(&app), both);
        assert_eq!(v.selected(&Target::Default), three);
        assert!(v.in_use(PREFIX));
        v.apps.clear();
        assert!(!v.in_use(PREFIX));
    }

    #[test]
    fn rejects_missing_local_and_unsafe_members_and_foreign_modules() {
        let mut v = view();
        for name in ["Local", "Missing", "a,b", "b sink_name=other"] {
            if name.starts_with(['a', 'b']) {
                v.outputs.push(Device {
                    name: name.into(),
                    label: name.into(),
                    airplay: true,
                });
            }
            assert!(v
                .destination(&Selection::from(["Kitchen".into(), name.into()]))
                .is_none());
        }
        assert!(Group::parse(
            1,
            COMBINE,
            "sink_name=waybar_airplay_group_other slaves=a,b"
        )
        .is_none());
        assert!(Group::parse(
            2,
            "module-null-sink",
            "sink_name=waybar_airplay_group slaves=a,b"
        )
        .is_none());
        assert!(airplay("raop_sink.office.local.192.168.1.3.7000", None));
        assert!(airplay("speaker", Some("raop")));
        assert!(!airplay(PREFIX, Some("raop")));
    }
}

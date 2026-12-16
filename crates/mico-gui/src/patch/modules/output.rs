//! Hardware playback destinations. The primary output is also the private preview
//! device. All other destinations live in the patch and follow normal undo/redo.
use crate::app::MicoApp;
use crate::icons::Icon;
use crate::widgets::meter;
use egui::Ui;
use mico_graph::{DeviceKind, Node, NodeKind};
use mico_ipc::Request;

impl MicoApp {
    pub(crate) fn output_name(&self, device: &str) -> String {
        self.device_name("sink", device)
    }

    pub(crate) fn output_selection<'a>(&'a self, device: Option<&'a str>) -> &'a str {
        device.unwrap_or_else(|| {
            self.status
                .as_ref()
                .map_or("default", |s| &s.monitor_selection)
        })
    }

    pub(crate) fn output_kind(&self, device: Option<&str>) -> DeviceKind {
        let selected = self.output_selection(device);
        if selected == "none" {
            return DeviceKind::Unknown;
        }
        let default = matches!(selected, "default" | "");
        // A pending change may still have the previous active endpoint in Status.
        // A named destination must never borrow that device's name or icon.
        let resolved = self
            .devices
            .iter()
            .find(|d| {
                d.class == "sink"
                    && if default {
                        d.is_default
                    } else {
                        d.name == selected
                    }
            })
            .or_else(|| {
                if device.is_some() {
                    return None;
                }
                self.status
                    .as_ref()?
                    .monitor
                    .as_ref()
                    .filter(|d| default || d.name == selected)
            });
        let Some(d) = resolved else {
            return DeviceKind::Unknown;
        };
        classify_output(d)
    }

    pub(crate) fn output_icon(&self, device: Option<&str>) -> Icon {
        match self.output_kind(device) {
            DeviceKind::Microphone => Icon::Microphone,
            DeviceKind::Headphones => Icon::Headphones,
            DeviceKind::Speakers => Icon::Speaker,
            DeviceKind::Display => Icon::Display,
            DeviceKind::Unknown => Icon::Plug,
        }
    }

    pub(super) fn playback_title(&self) -> &'static str {
        match self.output_kind(None) {
            DeviceKind::Microphone => "Mic monitor",
            DeviceKind::Headphones => "Headphones",
            DeviceKind::Speakers => "Speakers",
            DeviceKind::Display => "Display audio",
            DeviceKind::Unknown => "Playback",
        }
    }

    pub(super) fn output_body(&mut self, ui: &mut Ui, node: &Node, device: Option<&str>) {
        let current = self.output_selection(device).to_owned();
        if let Some(choice) = self.device_combo(
            ui,
            if device.is_none() {
                "monitor-device"
            } else {
                "extra-device"
            },
            "sink",
            &current,
            "Playback device",
        ) {
            if device.is_none() {
                self.link.send(Request::SetMonitor { device: choice });
            } else {
                let req = self.patch.edit(|g| {
                    if let Some(Node {
                        kind:
                            NodeKind::Output {
                                device: Some(saved),
                                ..
                            },
                        ..
                    }) = g.node_mut(&node.id)
                    {
                        *saved = choice;
                    }
                });
                self.send(req);
            }
        }
        self.gain_bar(ui, node, "Level");
        let m = if device.is_none() {
            self.meters.monitor
        } else {
            self.meters.mixes.get(&node.id).copied().unwrap_or_default()
        };
        meter(
            ui,
            m.peak,
            m.rms,
            &format!("{} output", self.title(node)),
            6.0,
        );
    }
}

/// Each backend reports its native form factor where possible and normalizes
/// Bluetooth transport. A recognizable device name beats the Bluetooth default.
fn classify_output(device: &mico_ipc::Device) -> DeviceKind {
    use DeviceKind::*;
    let inferred = DeviceKind::infer(&device.description, &device.name);
    match (device.kind, inferred) {
        // Generic USB and Bluetooth endpoints sometimes identify as speakers.
        (Speakers, Microphone | Headphones) => inferred,
        (Unknown, Unknown) if device.is_bluetooth() => Headphones,
        (Unknown, _) => inferred,
        (kind, _) => kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bluetooth_fallback_respects_explicit_devices() {
        for api in ["bluez5", "bluetooth"] {
            let mut d = mico_ipc::Device {
                name: "id".into(),
                description: "Q30".into(),
                class: "sink".into(),
                api: api.into(),
                is_default: false,
                kind: DeviceKind::Unknown,
            };
            assert_eq!(classify_output(&d), DeviceKind::Headphones);
            d.description = "Kitchen speaker".into();
            assert_eq!(classify_output(&d), DeviceKind::Speakers);
            d.description = "USB mic".into();
            assert_eq!(classify_output(&d), DeviceKind::Microphone);
            d.kind = DeviceKind::Display;
            assert_eq!(classify_output(&d), DeviceKind::Display);
        }
    }
}

//! Hardware playback destinations. The primary output is also the private preview
//! device. All other destinations live in the patch and follow normal undo/redo.
use crate::app::MicoApp;
use crate::icons::Icon;
use crate::widgets::meter;
use egui::Ui;
use mico_graph::{Node, NodeKind};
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

    pub(crate) fn output_icon(&self, device: Option<&str>) -> Icon {
        let selected = self.output_selection(device);
        if selected == "none" {
            return Icon::Plug;
        }
        let resolved = self
            .devices
            .iter()
            .find(|d| {
                d.class == "sink"
                    && match selected {
                        "default" | "" => d.is_default,
                        name => name == d.name,
                    }
            })
            .or_else(|| {
                if device.is_none() {
                    self.status.as_ref()?.monitor.as_ref()
                } else {
                    None
                }
            });
        let Some(d) = resolved else {
            return Icon::Plug;
        };
        // The backends expose durable ids and display names, but no common
        // form-factor enum. Avoid guessing that every Bluetooth sink is a headset.
        let name = format!("{} {}", d.description, d.name).to_lowercase();
        if [
            "headphone",
            "headset",
            "earbud",
            "earphone",
            "airpods",
            "audífono",
            "auricular",
        ]
        .iter()
        .any(|s| name.contains(s))
        {
            Icon::Headphones
        } else if ["hdmi", "displayport", "monitor"]
            .iter()
            .any(|s| name.contains(s))
        {
            Icon::Display
        } else {
            Icon::Speaker
        }
    }

    pub(super) fn output_body(&mut self, ui: &mut Ui, node: &Node, device: Option<&str>) {
        let current = self.output_selection(device).to_owned();
        if let Some(choice) =
            self.device_combo(ui, "monitor-device", "sink", &current, "Playback device")
        {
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

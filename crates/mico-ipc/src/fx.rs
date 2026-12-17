//! Effects: installed plugins, their controls, and the effects inserted on the microphone.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Plugin format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginFormat {
    Clap,
    Lv2,
    Ladspa,
    Vst3,
}

impl PluginFormat {
    pub fn prefix(self) -> &'static str {
        match self {
            PluginFormat::Clap => "clap",
            PluginFormat::Lv2 => "lv2",
            PluginFormat::Ladspa => "ladspa",
            PluginFormat::Vst3 => "vst3",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PluginFormat::Clap => "CLAP",
            PluginFormat::Lv2 => "LV2",
            PluginFormat::Ladspa => "LADSPA",
            PluginFormat::Vst3 => "VST3",
        }
    }
}

/// What kind of value a control holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    #[default]
    Float,
    Int,
    Toggle,
    /// Integer index into `choices`.
    Enum,
}

/// A richer way to draw a control than a plain slider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Widget {
    /// A level bar with a draggable threshold (in dB). The bar shows the level measured at
    /// the effect's input.
    Threshold,
}

/// One input control of a plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamInfo {
    /// Stable key: the CLAP param id, the LV2 port symbol, or the LADSPA port index.
    pub key: String,
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    #[serde(default)]
    pub kind: ParamKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<Widget>,
    /// Logarithmic scale (frequencies, times).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub log: bool,
    /// The end of the slider when the useful range is much smaller than the allowed one
    /// (a delay time): dragging stays there, a typed value may go up to `max`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slider_max: Option<f32>,
}

/// A read-only value a plugin reports (LV2 / LADSPA output control ports).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeterInfo {
    pub key: String,
    pub name: String,
    pub min: f32,
    pub max: f32,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// An installed plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginInfo {
    /// `clap:<id>`, `lv2:<uri>` or `ladspa:<unique id>`.
    pub reference: String,
    pub format: PluginFormat,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vendor: String,
    /// File or bundle the plugin comes from.
    pub path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub note_input: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native_editor: bool,
    pub audio_inputs: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sidechain_inputs: u32,
    pub audio_outputs: u32,
    pub params: Vec<ParamInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meters: Vec<MeterInfo>,
    /// Why Mico cannot run this plugin, if it cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
}

impl PluginInfo {
    pub fn param(&self, key: &str) -> Option<&ParamInfo> {
        self.params.iter().find(|p| p.key == key)
    }
}

/// Health of an inserted effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EffectStatus {
    Starting,
    Running,
    /// The effects process stopped; it is being restarted. Your mic passes through unprocessed.
    Restarting,
    /// The effect was turned off after it failed.
    Failed {
        reason: String,
    },
    /// The plugin is not installed (any more).
    Missing,
}

/// One effect on the microphone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectInfo {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub note_input: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native_editor: bool,
    /// Stable id of this instance.
    pub id: String,
    pub plugin: String,
    pub name: String,
    pub enabled: bool,
    pub status: EffectStatus,
    /// Notes the instrument holds now (MIDI pitches): played and not yet released, by any
    /// client or Keyboard. A note whose sound has ended is released.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_notes: Vec<u8>,
    /// Controls with their current values.
    pub params: Vec<ParamInfo>,
    pub values: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meters: Vec<MeterInfo>,
}

/// Live readings of one effect, sent with the meters.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EffectMeters {
    pub id: String,
    /// Level at the effect's input, dBFS (`null` = silence).
    #[serde(with = "crate::db_or_null")]
    pub input_rms: f32,
    #[serde(with = "crate::db_or_null")]
    pub input_peak: f32,
    /// Level leaving this effect slot, after applying bypass and the crossfade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<crate::MeterPair>,
    /// Values of the plugin's meters, in the order of [`EffectInfo::meters`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meters: Vec<f32>,
}

pub fn preset(reference: &str, id: &str) -> Option<BTreeMap<String, f32>> {
    let key = reference.strip_prefix("clap:site.paoloose.apps.mico.")?;
    if key == "eq" {
        let mut values = BTreeMap::new();
        for (b, hz) in [60., 120., 250., 500., 1000., 2500., 5000., 10000.]
            .into_iter()
            .enumerate()
        {
            for (j, v) in [1., 0., hz, 0., 0.707].into_iter().enumerate() {
                values.insert((5 * b + j).to_string(), v);
            }
        }
        let (band, ty, freq, gain, q) = match id {
            "clarity" => (5, 0., 3000., 3., 0.85),
            "warmth" => (1, 1., 180., 3., 0.707),
            "rumble" => (0, 3., 85., 0., 0.707),
            "harshness" => (6, 0., 4500., -4., 1.4),
            "flat" => return Some(values),
            _ => return None,
        };
        for (j, v) in [1., ty, freq, gain, q].into_iter().enumerate() {
            values.insert((5 * band + j).to_string(), v);
        }
        return Some(values);
    }
    if key == "compressor" {
        let (t, r, a, rel, k, makeup) = match id {
            "speech" => (-24., 4., 10., 100., 6., 0.),
            "broadcast" => (-28., 5., 4., 130., 8., 6.),
            "gentle" => (-18., 2., 20., 180., 12., 0.),
            "strong" => (-30., 8., 2., 80., 4., 8.),
            _ => return None,
        };
        return Some(
            [t, r, a, rel, k, makeup, 0., 100., 0., 80., 0.]
                .into_iter()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v))
                .collect(),
        );
    }
    let values: &[(u32, f32)] = match (key, id) {
        ("input-sensitivity", "automatic") => &[(1, 1.)],
        _ => return None,
    };
    Some(values.iter().map(|(k, v)| (k.to_string(), *v)).collect())
}

//! First-run tour and original, offline soundboard clips.
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};

use egui::RichText;

use crate::{MicoApp, theme};

impl MicoApp {
    pub(crate) fn guide(&mut self, ctx: &egui::Context) {
        let mut done = false;
        let board = self
            .patch
            .graph()
            .and_then(|g| g.boards().find(|n| !self.is_player(&n.id)))
            .map(|n| n.id.clone());
        let modal = egui::Modal::new(egui::Id::unique("getting-started")).frame(egui::Frame::window(&ctx.global_style()).inner_margin(22)).show(ctx, |ui| {
            ui.set_width(420.0_f32.min(ctx.content_rect().width() - 48.0));
            ui.label(RichText::new("Welcome to Mico").size(24.0).strong());
            ui.label("Mix your voice and sound effects into one microphone.");
            ui.add_space(12.0);
            for (title, body) in [
                ("1   Check your voice", "Open Mix, choose your microphone and press Check level. Speak for a few seconds and watch the meter."),
                ("2   Connect your call", "Choose Mico Mic in your call app. In use means an app has opened it. Check the output meter for signal."),
                ("3   Try a sound", "In Sounds, Preview locally plays up to five seconds on your device. A pad follows the destinations shown above it. Change those connections in Patch."),
            ] {
                ui.label(RichText::new(title).strong().color(theme::accent()));
                ui.label(body);
                ui.add_space(10.0);
            }
            ui.label(RichText::new("Opening Mico starts the virtual mic. Turn off removes it. Close the last window to stop a session started here.").color(theme::DIM));
            ui.add_space(14.0);
            ui.horizontal_wrapped(|ui| {
                if let Some(board) = board {
                    let empty = self.board_clips(&board).next().is_none();
                    let action = if empty {"Add 3 starter sounds"} else {"Open soundboard"};
                    if ui.add(egui::Button::new(RichText::new(action).strong().color(theme::ON_ACCENT)).fill(theme::accent())).clicked() {
                        self.open_board(&board);
                        if empty { self.add_starters(&board); }
                        done = true;
                    }
                }
                if ui.button("Open Mix").clicked() { self.view = crate::shell::View::Mix; done = true; }
                if ui.button("Explore Patch").clicked() {
                    self.view = crate::shell::View::Patch;
                    done = true;
                }
            });
            ui.label(theme::caption("Mute Mico Mic stops the whole mix from reaching your call."));
        });
        if done || modal.should_close() {
            self.show_guide = false;
            self.save_desktop();
        }
    }

    pub(crate) fn add_starters(&mut self, board: &str) {
        self.open_board(board);
        self.board.active.clear();
        match starters(
            &mico_config::Paths::from_env()
                .cache_dir
                .join("starter-sounds"),
        ) {
            Ok(files) => self.import(files),
            Err(e) => self.toast(format!("Could not prepare starter sounds: {e}")),
        }
    }
}

const RATE: u32 = 24000;

fn starters(dir: &Path) -> Result<Vec<PathBuf>, hound::Error> {
    std::fs::create_dir_all(dir)?;
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut paths = Vec::new();
    for (name, samples) in starter_samples() {
        let path = dir.join(format!("{name}.wav"));
        let peak = samples.iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
        let mut writer = hound::WavWriter::create(&path, spec)?;
        for x in samples {
            writer.write_sample((x * 15000.0 / peak) as i16)?;
        }
        writer.finalize()?;
        paths.push(path);
    }
    Ok(paths)
}

pub(crate) fn starter_samples() -> [(&'static str, Vec<f32>); 3] {
    let mut seed = 7105_u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as f32 / u32::MAX as f32
    };
    let rate = RATE as f32;
    let mut applause = vec![0.0_f32; 2 * RATE as usize];
    // Stagger palm impacts with a short noisy tail and a damped resonance.
    for _ in 0..130 {
        let start = (random() * 1.75 * rate) as usize;
        let pitch = 750.0 + 650.0 * random();
        let mut prev = 0.0;
        for (i, x) in applause[start..].iter_mut().take(2400).enumerate() {
            let t = i as f32 / rate;
            let noise = random() - 0.5;
            *x += (noise - prev + 0.45 * (TAU * pitch * t).sin()) * (-65.0 * t).exp();
            prev = noise;
        }
    }
    let chime = (0..RATE)
        .map(|i| {
            let t = i as f32 / rate;
            let bell = |f: f32, t: f32| (TAU * f * t).sin() * (-6.0 * t).exp();
            bell(784.0, t) + bell(1174.66, (t - 0.16).max(0.0))
        })
        .collect();
    let pop = (0..RATE / 4)
        .map(|i| {
            let t = i as f32 / rate;
            (TAU * (170.0 * t + 2100.0 * t * t)).sin() * (-32.0 * t).exp()
        })
        .collect();
    [("Applause", applause), ("Chime", chime), ("Pop", pop)]
}

#[test]
fn starter_clips_are_audible_and_have_headroom() {
    let dir = tempfile::tempdir().unwrap();
    let paths = starters(dir.path()).unwrap();
    assert_eq!(paths.len(), 3);
    for path in paths {
        let mut reader = hound::WavReader::open(path).unwrap();
        assert_eq!(reader.spec().sample_rate, RATE);
        let peak = reader
            .samples::<i16>()
            .map(|s| s.unwrap().abs())
            .max()
            .unwrap();
        assert!((14999..=15001).contains(&peak));
    }
}

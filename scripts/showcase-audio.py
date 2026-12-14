"""Refresh silent showcase measurements. Requires numpy and the pinned test plugins."""

import itertools
import json
import os
import subprocess as sp
import tempfile
from pathlib import Path

import numpy as np

RATE = 48000
FPS = 30
ROOT = Path("target/test-plugins").resolve()
HOST = Path(os.getenv("CARGO_TARGET_DIR", "target")) / "debug/mico-fx-host"


def process(folder, samples, reference, plugin, *settings):
    src, dst = folder / "in.wav", folder / "out.wav"
    sp.run(
        [
            "ffmpeg",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "f32le",
            "-ar",
            str(RATE),
            "-i",
            "-",
            "-c:a",
            "pcm_f32le",
            src,
        ],
        input=samples.astype("<f4").tobytes(),
        check=True,
    )
    args = [HOST, "--process", reference, plugin, src, dst]
    for setting in settings:
        args.extend(["--set", setting])
    report = json.loads(sp.check_output(args))
    if report["non_finite_samples"]:
        raise ValueError(f"Non-finite samples from {reference}")
    result = np.frombuffer(
        sp.check_output(
            ["ffmpeg", "-loglevel", "error", "-i", dst, "-f", "f32le", "-"]
        ),
        "<f4",
    )
    # Correlate speech to account for additional buffering beyond reported latency.
    start = RATE * 2
    corr = np.correlate(
        result[start : start + 20000], samples[start : start + 6000], "valid"
    )
    delay = int(corr.argmax())
    print(reference, report, "measured delay", delay)
    return np.pad(result[delay:], (0, delay))


def db(x):
    return 20 * np.log10(np.maximum(x, 1e-6))


def rms(x):
    return np.sqrt(np.mean(x * x))


def measure():
    sp.run(["sh", "scripts/fetch-test-plugins.sh"], check=True)
    sp.run(["cargo", "build", "--locked", "-p", "mico-fx-host"], check=True)
    speech = np.frombuffer(
        sp.check_output(
            [
                "ffmpeg",
                "-loglevel",
                "error",
                "-ss",
                "10",
                "-i",
                ROOT / "speech/src/speech.ogg",
                "-t",
                "10",
                "-ac",
                "1",
                "-ar",
                str(RATE),
                "-f",
                "f32le",
                "-",
            ]
        ),
        "<f4",
    )
    speech = speech * (0.76 / np.abs(speech).max())
    speech[:RATE] = 0
    speech[3 * RATE : 4 * RATE] = 0
    speech[5 * RATE : 6 * RATE] *= 0.4
    rng = np.random.default_rng(29)
    t = np.arange(len(speech)) / RATE
    noise = rng.normal(0, 0.009, len(t)) + 0.012 * np.sin(220 * np.pi * t)
    raw = speech + noise
    # LSP 1.2.37 CLAP IDs for attack threshold, ratio, makeup, attack and lookahead.
    with tempfile.TemporaryDirectory() as tmp:
        clean = process(
            Path(tmp),
            raw,
            "ladspa:9354877",
            ROOT / "rnnoise-1.22/extracted/linux-rnnoise/ladspa/librnnoise_ladspa.so",
        )
        comp = process(
            Path(tmp),
            clean,
            "clap:in.lsp-plug.compressor_mono",
            ROOT / "lsp-1.2.37/extracted/usr/lib/clap/lsp-plugins.clap",
            "1494456044=-24",
            "1503151474=0.6",
            "1545290667=5",
            "1494745332=0.05",
            "3851291647=0.85",
        )
    gap = slice(RATE // 2, RATE)
    reduction = db(rms(raw[gap])) - db(rms(clean[gap]))

    def crest(x):
        return db(abs(x).max()) - db(rms(x))

    print(
        "Gap attenuation",
        reduction,
        "dB. Crest before/after",
        crest(clean),
        crest(comp),
    )
    if not (reduction > 6 and crest(clean) > crest(comp) and rms(comp) > 0.001):
        raise ValueError("Check processing before updating measurements")
    notes = np.array([60, 64, 67, 72, 69, 67, 64, 62])[(t * 2).astype(int) % 8]
    phase = np.cumsum(440 * 2 ** ((notes - 69) / 12) / RATE)
    carrier = 0.35 * (2 * (phase % 1) - 1) * np.exp(-2 * (t % 0.5))
    other = 0.24 * np.sin(2 * np.pi * phase * 1.5) * np.exp(-4 * (t % 0.5))
    # Each frame contains five peak/RMS pairs, four spectra, a scope,
    # the keyboard pitch, correlation, 64 side/mid points and right-channel RMS.
    rows = []
    window = np.hanning(4096)
    edges = np.rint(np.geomspace(20, 20000, 65) * 4096 / RATE).astype(int)
    for i in range(8 * FPS):
        end = RATE // 2 + (i + 1) * RATE // FPS
        a, b, c, d, e = [
            x[end - 4096 : end] for x in (raw, clean, comp, carrier, other)
        ]
        left, right = d + e, d - e
        row = []
        for x in (a, b, c, d, left):
            row.extend(-2 * db(np.array([abs(x).max(), rms(x)])))
        for x in (a, b, c, d):
            bins = abs(np.fft.rfft(x * window)) * 2 / window.sum()
            row.extend(
                [
                    -2 * db(max(bins[low : max(low + 1, high)]))
                    for low, high in itertools.pairwise(edges)
                ]
            )
        row.extend(128 + 127 * a[-512::4])
        row.extend([notes[end - 1], 128 + 127 * np.corrcoef(left, right)[0, 1]])
        row.extend(128 + 127 * np.column_stack((e[-512::8], d[-512::8])).flatten())
        row.append(-2 * db(rms(right)))
        rows.append(row)
    # The skyline on the website follows the peak envelope of this same phrase.
    peaks = [round(float(frame[0]) / -2, 1) for frame in rows]
    Path("site/src/assets/speech-peaks.json").write_text(json.dumps(peaks) + "\n")
    Path("crates/mico-showcase/src/meters.bin").write_bytes(
        np.rint(rows).clip(0, 255).astype("u1").tobytes()
    )


if __name__ == "__main__":
    measure()

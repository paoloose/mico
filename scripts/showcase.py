"""cargo xtask showcase — headless film build. Run from the workspace root."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile

# Poster frames are chosen after the patch settles.
SCENES = dict(hero=254, voice=293, board=155, apps=220, creative=238, drop=53, lfo=103, library=2)
DURATIONS = dict(hero=9, drop=4, lfo=4)
EXTRAS = dict(record=170, meter=120, window=120)
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
BIN = TARGET / "debug/mico-showcase"


def inspect(path, size, seconds):
    raw = sp.check_output(["ffprobe", "-v", "error", "-show_streams", "-of", "json", path])
    streams = json.loads(raw)["streams"]
    if len(streams) != 1:
        raise ValueError(f"{path} must contain just one silent video stream")
    v = streams[0]
    if ((v["width"], v["height"]) != size or v["codec_name"] != "h264"
            or int(v["nb_frames"]) != seconds * 60 or v["r_frame_rate"] != "60/1"):
        raise ValueError(f"Bad encoding: {path}")


def build(scene, size, dest, args):
    w, h = size
    # Supersample thin cables and text before chroma subsampling.
    factor = 1 if args.preview else 1.25
    x, y = int(w * factor), int(h * factor)
    cmd = [BIN, scene, str(x), str(y)]
    still = scene == "library"
    if still:
        cmd += ["--transparent", "--frame", str(SCENES[scene] if args.frame is None else args.frame)]
    elif args.frame is not None:
        cmd += ["--frame", str(args.frame)]
    filters = f"vflip,scale={w}:{h}:flags=lanczos"
    encoder = ["ffmpeg", "-loglevel", "error", "-y", "-f", "rawvideo", "-s", f"{x}x{y}",
               "-pix_fmt", "rgba", "-framerate", "60", "-i", "-", "-vf", filters]
    if args.frame is None and not still:
        encoder += ["-an", "-c:v", "libx264", "-threads", "6", "-preset", "veryfast",
                    "-crf", "16", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    if still and dest.suffix == ".webp":
        encoder += ["-lossless", "1"]
    with tempfile.TemporaryDirectory(dir=dest.parent) as folder:
        tmp = Path(folder) / dest.name
        with sp.Popen(cmd, stdout=sp.PIPE) as render:
            try:
                sp.run([*encoder, tmp], stdin=render.stdout, check=True)
            finally:
                render.stdout.close()
            if render.wait():
                raise RuntimeError(f"Render failed for {scene}")
        if args.frame is None and not still:
            inspect(tmp, size, DURATIONS.get(scene, 7))
            frame = (SCENES | EXTRAS)[scene]
            poster = tmp.with_suffix(".webp")
            sp.run(["ffmpeg", "-loglevel", "error", "-ss", str(frame/60), "-i", tmp,
                    "-frames:v", "1", "-quality", "94", poster], check=True)
            poster.replace(dest.with_suffix(".webp"))
        tmp.replace(dest)


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--scene", choices=SCENES | EXTRAS)
    cli.add_argument("--preview", action="store_true")
    cli.add_argument("--frame", type=int)
    args = cli.parse_args()
    sp.run(["cargo", "build", "--locked", "-p", "mico-showcase", "--features", "render"], check=True)
    sample = args.preview or args.frame is not None or args.scene in EXTRAS
    root = TARGET / "showcase" if sample else Path("site/public/showcase")
    root.mkdir(exist_ok=True, parents=True)
    manifest = root / "manifest.json"
    entries = json.loads(manifest.read_text()) if manifest.exists() else {}
    with BIN.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256")
    digest.update(Path(__file__).read_bytes())
    for scene in [args.scene] if args.scene else SCENES:
        for suffix, size in ([("", (960, 540))] if sample else
                             [("", (1920, 1080)), ("-mobile", (864, 1080))]):
            if scene == "library" and suffix:
                continue
            key = scene + suffix
            dest = root / (key + (".mp4" if args.frame is None else f"-{args.frame}.png"))
            if scene == "library" and args.frame is None:
                dest = dest.with_suffix(".webp")
            print(dest, flush=True)
            if not sample and entries.get(key) == digest.hexdigest() and dest.exists() and dest.with_suffix(".webp").exists():
                if scene != "library":
                    inspect(dest, size, DURATIONS.get(scene, 7))
                continue
            build(scene, size, dest, args)
            if not sample:
                entries[key] = digest.hexdigest()
                manifest.write_text(json.dumps(entries, indent=2))


if __name__ == "__main__":
    main()

import peaks from '~/assets/speech-peaks.json';

// Sample the same voice as the cleanup film. Interpolate across the end of
// the recording too, so the signal can run continuously in either direction.
const amplitude = peaks.map(db => 10 ** (db / 20));
function sample(position: number) {
  const i = Math.floor(position);
  const t = position - i;
  const a = amplitude[i % amplitude.length]!;
  const b = amplitude[(i + 1) % amplitude.length]!;
  return a + (b - a) * t * t * (3 - 2 * t);
}

export function signal(seconds: number, count = 240) {
  let bars = '', tips = '', ribbon = '', echo = '';
  const playhead = seconds * 12;
  const phase = seconds * 2.4;
  const taper = count < 100 ? 7 : 5;
  for (let i = 0; i < count; i++) {
    const u = (i + .5) / count;
    const x = (1600 * u).toFixed(1);
    // Two channels converge on the app. Keep the controls in the quiet center.
    const distance = Math.abs(2 * u - 1);
    const edge = Math.min(1, distance ** taper * 4);
    const position = playhead + distance * 82 + (u < .5 ? 38 : 114);
    const level = sample(position);
    const tail = sample(position + 2.5);
    const h = 4 + (10 + 161 * edge) * (.72 * level + .28 * tail);
    const y = (148 - h).toFixed(1);
    bars += `M${x} 148V${y}`;
    if (edge > .05) tips += `M${x} ${(148 - h - edge * (4 + 30 * tail)).toFixed(1)}v.1`;
    // Thread two phase-shifted traces through the gap between the channels.
    const wave = distance * 14 + phase;
    const spread = (1 - edge) * (4 + 11 * Math.sin(distance * 6 - phase / 2) ** 2);
    const pen = i ? 'L' : 'M';
    ribbon += `${pen}${x} ${(148 + Math.sin(wave) * spread).toFixed(1)}`;
    echo += `${pen}${x} ${(148 - Math.sin(wave + .8) * spread).toFixed(1)}`;
  }
  return { bars, tips, ribbon, echo };
}

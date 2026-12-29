// The end-of-time bell, synthesized so there is no sound file to ship.
// The engine decides WHEN it rings (hardout-core's alerts.rs).
//
// There is no way to tell from here that a computer is muted or has no sound
// output, which is why the Test button exists.

/** Partials of a struck bell: frequency (Hz), level, ring time (s). */
const PARTIALS: [number, number, number][] = [
  [880, 0.4, 2.4],
  [1760, 0.2, 1.6],
  [2430, 0.12, 1.0],
  [3520, 0.06, 0.6],
];

export async function ringBell(): Promise<void> {
  // A new context each time, because one keeps the output it started with:
  // speakers plugged in since then would stay silent.
  const audio = new AudioContext();
  const start = audio.currentTime;
  for (const [freq, level, ring] of PARTIALS) {
    const osc = audio.createOscillator();
    const gain = audio.createGain();
    osc.frequency.value = freq;
    gain.gain.setValueAtTime(level, start);
    gain.gain.exponentialRampToValueAtTime(0.0001, start + ring);
    osc.connect(gain).connect(audio.destination);
    osc.start(start);
    osc.stop(start + ring);
  }
  await new Promise((done) => setTimeout(done, 3000));
  await audio.close();
}

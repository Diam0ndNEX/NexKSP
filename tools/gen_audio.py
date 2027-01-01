#!/usr/bin/env python3
"""NexKSP Phase 1 #7 — generate the v1 audio assets (machine-generated,
never hand-typed; same convention as gen_catalog.py & friends).

Outputs 44.1 kHz 16-bit mono WAVs into crates/nksp-app/assets/audio/:

  engine_loop.wav  ~2 s seamless rumble loop (rate/volume driven by
                   throttle in-app)
  impact.wav       ~0.4 s touchdown/crash thud
  splash.wav       ~0.6 s water entry
  stage.wav        ~0.3 s stage-separation clank
  ui_click.wav     ~0.08 s soft tick
  music_main.wav   ~32 s seamless KSP-style ambient loop
                   (Am–F–C–G pads, slow attack/release, vibrato, air)

Pure stdlib (wave + math + struct) — no numpy dependency.
"""
import math
import os
import random
import struct
import wave

RATE = 44100
OUT = os.path.join(os.path.dirname(__file__), "..", "crates", "nksp-app", "assets", "audio")


def write_wav(name: str, samples: list[float]):
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, name)
    frames = bytearray()
    for s in samples:
        v = int(max(-1.0, min(1.0, s)) * 32767)
        frames += struct.pack("<h", v)
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(bytes(frames))
    print(f"{name}: {len(samples) / RATE:.2f} s, {os.path.getsize(path)} bytes")


def crossfade_loop(samples: list[float], fade_s: float = 0.05) -> list[float]:
    """Make a loop seamless by crossfading the tail over the head."""
    n = int(fade_s * RATE)
    out = samples[:]
    for i in range(n):
        a = i / n
        out[len(samples) - n + i] = samples[len(samples) - n + i] * (1 - a) + samples[i] * a
    return out[: len(samples) - n]


def lowpass_noise(n: int, coeff: float, seed: int = 7) -> list[float]:
    rng = random.Random(seed)
    out = []
    y = 0.0
    for _ in range(n):
        y += coeff * (rng.uniform(-1, 1) - y)
        out.append(y)
    return out


def engine_loop() -> list[float]:
    n = 2 * RATE
    s = []
    for i in range(n):
        t = i / RATE
        am = 1.0 + 0.3 * math.sin(2 * math.pi * 7.0 * t)
        rumble = (
            0.50 * math.sin(2 * math.pi * 90.0 * t)
            + 0.30 * math.sin(2 * math.pi * 181.0 * t)
            + 0.18 * math.sin(2 * math.pi * 271.0 * t)
        ) * am
        s.append(rumble)
    # One-pole filtered white noise stream blended over the rumble.
    rng = random.Random(7)
    y = 0.0
    for i in range(n):
        y += 0.02 * (rng.uniform(-1, 1) - y)
        s[i] = s[i] * 0.7 + y * 1.6
    return crossfade_loop([x * 0.5 for x in s])


def impact() -> list[float]:
    n = int(0.4 * RATE)
    s = []
    for i in range(n):
        t = i / RATE
        env = math.exp(-t * 14.0)
        thud = math.sin(2 * math.pi * 60.0 * t + 2.0 * math.sin(2 * math.pi * 8.0 * t))
        # Deterministic hash noise (no RNG state across iterations).
        noise = (math.sin(i * 12.9898) * 43758.5453) % 1.0 - 0.5
        s.append((0.8 * thud + 0.2 * noise * 2.0) * env)
    return s


def splash() -> list[float]:
    n = int(0.6 * RATE)
    rng = random.Random(11)
    s = []
    y = 0.0
    for i in range(n):
        t = i / RATE
        env = math.exp(-t * 6.0)
        y += 0.3 * (rng.uniform(-1, 1) - y)  # band-ish noise
        s.append(y * 2.2 * env)
    return s


def stage() -> list[float]:
    n = int(0.3 * RATE)
    rng = random.Random(13)
    s = []
    for i in range(n):
        t = i / RATE
        env = math.exp(-t * 22.0)
        clank = math.sin(2 * math.pi * 210.0 * t) + 0.5 * math.sin(2 * math.pi * 431.0 * t)
        s.append((0.6 * clank + 0.4 * rng.uniform(-1, 1)) * env * 0.8)
    return s


def ui_click() -> list[float]:
    n = int(0.08 * RATE)
    s = []
    for i in range(n):
        t = i / RATE
        env = math.exp(-t * 60.0)
        s.append(0.5 * math.sin(2 * math.pi * 1200.0 * t) * env)
    return s


def music_main() -> list[float]:
    """Am–F–C–G pads, 8 s per chord, overlapping envelopes."""
    chords = [
        [220.00, 261.63, 329.63],  # Am
        [174.61, 220.00, 261.63],  # F
        [196.00, 261.63, 329.63],  # C/G
        [196.00, 246.94, 293.66],  # G
    ]
    chord_s = 8.0
    total = chord_s * len(chords)
    n = int(total * RATE)
    out = [0.0] * n
    rng = random.Random(17)
    # Air: faint filtered noise bed.
    y = 0.0
    for i in range(n):
        y += 0.004 * (rng.uniform(-1, 1) - y)
        out[i] = y * 3.0
    for ci, chord in enumerate(chords):
        start = ci * chord_s
        end = start + chord_s + 1.0  # 1 s release overlaps the next chord
        i0 = int(start * RATE)
        i1 = min(n, int(end * RATE))
        for i in range(i0, i1):
            t = (i - i0) / RATE
            # Envelope: 1 s attack, sustain, 1 s release.
            if t < 1.0:
                env = t
            elif t > chord_s:
                env = max(0.0, 1.0 - (t - chord_s))
            else:
                env = 1.0
            env = env * env * (3 - 2 * env)  # smoothstep
            sample = 0.0
            for f in chord:
                vib = 1.0 + 0.003 * math.sin(2 * math.pi * 5.0 * t)
                sample += math.sin(2 * math.pi * f * vib * t)
                sample += 0.4 * math.sin(2 * math.pi * (f / 2.0) * t)  # sub octave
            out[i] += sample * env * 0.10
    return crossfade_loop([x * 0.9 for x in out], fade_s=1.0)


if __name__ == "__main__":
    write_wav("engine_loop.wav", engine_loop())
    write_wav("impact.wav", impact())
    write_wav("splash.wav", splash())
    write_wav("stage.wav", stage())
    write_wav("ui_click.wav", ui_click())
    write_wav("music_main.wav", music_main())
    print("done")
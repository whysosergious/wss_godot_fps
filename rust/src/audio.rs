//! Procedurally synthesised sounds, so there's something punchy before real assets exist.

use godot::classes::{audio_stream_wav, AudioStreamWav};
use godot::prelude::*;

const RATE: u32 = 44_100;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        // xorshift32 → [-1, 1]
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn to_stream(samples: &[f32]) -> Gd<AudioStreamWav> {
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    let mut bytes = PackedByteArray::new();
    bytes.resize(samples.len() * 2);
    for (i, s) in samples.iter().enumerate() {
        let v = ((s / peak) * 0.95 * i16::MAX as f32) as i16;
        let [lo, hi] = v.to_le_bytes();
        bytes[i * 2] = lo;
        bytes[i * 2 + 1] = hi;
    }
    let mut wav = AudioStreamWav::new_gd();
    wav.set_format(audio_stream_wav::Format::FORMAT_16_BITS);
    wav.set_mix_rate(RATE as i32);
    wav.set_stereo(false);
    wav.set_data(&bytes);
    wav
}

/// Revolver shot in a concrete room: sharp crack, chesty thump, long slap-back tail.
pub fn gunshot(seed: u32) -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 1.6) as usize;
    let mut rng = Rng(seed | 1);
    let mut out = vec![0.0f32; len];
    let (mut lp1, mut lp2, mut prev) = (0.0f32, 0.0f32, 0.0f32);
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let n = rng.next();
        // crack: high-passed noise, very fast decay
        let hp = n - prev;
        prev = n;
        let crack = hp * (-t / 0.006).exp() * 1.4;
        // body: low-passed noise
        lp1 += (n - lp1) * 0.18;
        let body = lp1 * (-t / 0.06).exp() * 2.2;
        // thump: falling sine
        let f = 48.0 + 70.0 * (-t / 0.03).exp();
        let thump = (std::f32::consts::TAU * f * t).sin() * (-t / 0.11).exp() * 0.9;
        // room tail: dark noise, slow decay
        lp2 += (n - lp2) * 0.04;
        let tail = lp2 * (-t / 0.45).exp() * 1.6 * (1.0 - (-t / 0.02).exp());
        *o = crack + body + thump + tail;
    }
    // slap-back echoes off the walls
    for (delay, gain) in [(0.043f32, 0.35f32), (0.071, 0.25), (0.113, 0.18), (0.167, 0.12)] {
        let d = (delay * RATE as f32) as usize;
        for i in (d..len).rev() {
            out[i] += out[i - d] * gain;
        }
    }
    for s in out.iter_mut() {
        *s = (*s * 1.6).tanh();
    }
    to_stream(&out)
}

/// Bullet hitting concrete: short crunch with a gritty spray.
pub fn impact(seed: u32) -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 0.5) as usize;
    let mut rng = Rng(seed | 1);
    let mut out = vec![0.0f32; len];
    let mut lp = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let n = rng.next();
        lp += (n - lp) * 0.3;
        let crunch = lp * (-t / 0.035).exp() * 1.5;
        // grit: sparse clicks
        let grit = if rng.next() > 0.93 { rng.next() * (-t / 0.15).exp() } else { 0.0 };
        let knock = (std::f32::consts::TAU * 140.0 * t).sin() * (-t / 0.02).exp() * 0.6;
        *o = (crunch + grit * 0.6 + knock).tanh();
    }
    to_stream(&out)
}

/// Hammer falling on an empty chamber.
pub fn dry_click() -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 0.08) as usize;
    let mut rng = Rng(777);
    let out: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            rng.next() * (-t / 0.004).exp() + (std::f32::consts::TAU * 2200.0 * t).sin() * (-t / 0.01).exp() * 0.4
        })
        .collect();
    to_stream(&out)
}

/// Door / gate hitting its stop: a dull thump with a short metallic ring and rattle.
/// `metal` 0 = heavy door, 1 = light gate (less thump, brighter ring).
pub fn door_slam(seed: u32, metal: f32) -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 0.9) as usize;
    let mut rng = Rng(seed | 1);
    let mut out = vec![0.0f32; len];
    let (mut lp, mut lp2) = (0.0f32, 0.0f32);
    let tau = std::f32::consts::TAU;
    let ring = [(310.0f32, 0.5f32), (523.0, 0.35), (797.0, 0.25), (1210.0, 0.15)];
    let shift = 1.0 + metal * 0.6;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let n = rng.next();
        lp += (n - lp) * 0.08;
        lp2 += (n - lp2) * 0.35;
        let f = 62.0 + 40.0 * (-t / 0.02).exp();
        let thump = (tau * f * t).sin() * (-t / 0.12).exp() * (1.3 - metal);
        let knock = lp * (-t / 0.05).exp() * 2.0;
        let mut r = 0.0;
        for (k, (hz, a)) in ring.iter().enumerate() {
            r += (tau * hz * shift * t + k as f32).sin() * a * (-t / (0.18 + 0.1 * metal)).exp();
        }
        // loose hardware rattling for a moment after
        let rattle = if rng.next() > 0.9 { lp2 * (-t / 0.09).exp() * 1.5 } else { 0.0 };
        // a little room
        let tail = lp * (-t / 0.35).exp() * 0.5 * (1.0 - (-t / 0.02).exp());
        *o = thump + knock + r * (0.25 + 0.35 * metal) + rattle + tail;
    }
    for s in out.iter_mut() {
        *s = (*s * 1.3).tanh();
    }
    to_stream(&out)
}

// ── enemies / damage ─────────────────────────────────────────────────────────

/// Seamless rotor hum loop (exactly whole cycles, set to loop): blade buzz + motor whine
/// + soft air noise. Pitch it up with thrust.
pub fn drone_hum() -> Gd<AudioStreamWav> {
    let len = RATE as usize; // 1 s; every partial below is a whole number of Hz → seamless
    let mut rng = Rng(4242);
    let tau = std::f32::consts::TAU;
    let mut lp = 0.0f32;
    let mut out = vec![0.0f32; len];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        // blade pass ~ 96 Hz with a buzzy spectrum, slight 4 Hz flutter between rotors
        let flutter = 1.0 + 0.25 * (tau * 4.0 * t).sin();
        let mut buzz = 0.0;
        for (k, a) in [(1.0f32, 1.0f32), (2.0, 0.55), (3.0, 0.35), (5.0, 0.2), (7.0, 0.12)] {
            buzz += (tau * 96.0 * k * t).sin() * a;
        }
        let whine = (tau * 1180.0 * t).sin() * 0.12 + (tau * 1770.0 * t).sin() * 0.06;
        lp += (rng.next() - lp) * 0.12;
        *o = buzz * 0.35 * flutter + whine + lp * 0.9;
    }
    let mut wav = to_stream(&out);
    wav.set_loop_mode(audio_stream_wav::LoopMode::FORWARD);
    wav.set_loop_begin(0);
    wav.set_loop_end(len as i32);
    wav
}

/// Drone shot: a hard electric snap with a falling zap and a short room tail.
pub fn drone_shot(seed: u32) -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 0.7) as usize;
    let mut rng = Rng(seed | 1);
    let tau = std::f32::consts::TAU;
    let (mut lp, mut prev, mut phase) = (0.0f32, 0.0f32, 0.0f32);
    let mut out = vec![0.0f32; len];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let n = rng.next();
        let hp = n - prev;
        prev = n;
        let snap = hp * (-t / 0.004).exp() * 1.2;
        let f = 220.0 + 1900.0 * (-t / 0.025).exp();
        phase += tau * f / RATE as f32;
        let zap = (phase.sin() + 0.4 * (phase * 2.0).sin().signum()) * (-t / 0.07).exp() * 0.7;
        lp += (n - lp) * 0.05;
        let tail = lp * (-t / 0.25).exp() * 1.2 * (1.0 - (-t / 0.01).exp());
        *o = snap + zap + tail;
    }
    for s in out.iter_mut() {
        *s = (*s * 1.5).tanh();
    }
    to_stream(&out)
}

/// Rising whine while the drone's gun charges a burst (~0.45 s).
pub fn drone_charge() -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 0.5) as usize;
    let tau = std::f32::consts::TAU;
    let mut phase = 0.0f32;
    let out: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let f = 500.0 + 2600.0 * (t / 0.5).powf(1.6);
            phase += tau * f / RATE as f32;
            let env = (t / 0.05).min(1.0) * (1.0 - ((t - 0.45) / 0.05).clamp(0.0, 1.0));
            (phase.sin() * 0.6 + (phase * 1.5).sin() * 0.25) * env * (0.4 + 0.6 * t / 0.5)
        })
        .collect();
    to_stream(&out)
}

/// A bullet hitting thin armour: bright clank, ringing plates, a crackle of sparks.
pub fn metal_hit(seed: u32) -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 0.6) as usize;
    let mut rng = Rng(seed | 1);
    let tau = std::f32::consts::TAU;
    let ring = [(1320.0f32, 0.5f32), (2150.0, 0.35), (3410.0, 0.25), (870.0, 0.4)];
    let mut lp = 0.0f32;
    let mut out = vec![0.0f32; len];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let n = rng.next();
        lp += (n - lp) * 0.4;
        let clank = lp * (-t / 0.012).exp() * 2.0;
        let mut r = 0.0;
        for (k, (hz, a)) in ring.iter().enumerate() {
            r += (tau * hz * t + k as f32 * 1.3).sin() * a * (-t / (0.08 + 0.03 * k as f32)).exp();
        }
        let crackle = if rng.next() > 0.96 { rng.next() * (-t / 0.2).exp() } else { 0.0 };
        *o = clank + r * 0.6 + crackle * 0.5;
    }
    for s in out.iter_mut() {
        *s = (*s * 1.2).tanh();
    }
    to_stream(&out)
}

/// Drone blowing apart: a deep boom, a crackling burst and debris pattering down.
pub fn explosion(seed: u32) -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 2.4) as usize;
    let mut rng = Rng(seed | 1);
    let tau = std::f32::consts::TAU;
    let (mut lp, mut lp2) = (0.0f32, 0.0f32);
    let mut out = vec![0.0f32; len];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let n = rng.next();
        lp += (n - lp) * 0.06;
        lp2 += (n - lp2) * 0.012;
        let f = 38.0 + 60.0 * (-t / 0.08).exp();
        let boom = (tau * f * t).sin() * (-t / 0.35).exp() * 1.4;
        let blast = lp * (-t / 0.18).exp() * 3.0;
        let rumble = lp2 * (-t / 0.9).exp() * 4.0 * (1.0 - (-t / 0.05).exp());
        let crackle = if rng.next() > 0.97 { rng.next() * (-t / 0.6).exp() * 0.8 } else { 0.0 };
        let debris = if t > 0.5 && rng.next() > 0.995 { rng.next() * (-(t - 0.5) / 0.6).exp() * 0.7 } else { 0.0 };
        *o = boom + blast + rumble + crackle + debris;
    }
    for (delay, gain) in [(0.06f32, 0.3f32), (0.11, 0.2), (0.19, 0.12)] {
        let d = (delay * RATE as f32) as usize;
        for i in (d..len).rev() {
            out[i] += out[i - d] * gain;
        }
    }
    for s in out.iter_mut() {
        *s = (*s * 1.4).tanh();
    }
    to_stream(&out)
}

/// A round passing close by the ear: a sharp supersonic snap with a short tearing whoosh.
pub fn whiz(seed: u32) -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 0.35) as usize;
    let mut rng = Rng(seed | 1);
    let (mut lp, mut prev) = (0.0f32, 0.0f32);
    let mut out = vec![0.0f32; len];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let n = rng.next();
        let hp = n - prev;
        prev = n;
        let crack = hp * (-t / 0.003).exp() * 1.5;
        // whoosh: band of noise sweeping down, swelling in then gone
        let k = 0.5 * (-t / 0.06).exp() + 0.05;
        lp += (n - lp) * k;
        let env = (t / 0.02).min(1.0) * (-t / 0.07).exp();
        *o = crack + lp * env * 2.5;
    }
    to_stream(&out)
}

/// Getting hit: a muffled body thud with a short low ring.
pub fn hurt(seed: u32) -> Gd<AudioStreamWav> {
    let len = (RATE as f32 * 0.5) as usize;
    let mut rng = Rng(seed | 1);
    let tau = std::f32::consts::TAU;
    let mut lp = 0.0f32;
    let mut out = vec![0.0f32; len];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        lp += (rng.next() - lp) * 0.04;
        let f = 70.0 + 90.0 * (-t / 0.03).exp();
        let thud = (tau * f * t).sin() * (-t / 0.09).exp() * 1.3;
        let ring = (tau * 180.0 * t).sin() * (-t / 0.2).exp() * 0.25;
        *o = thud + lp * (-t / 0.05).exp() * 2.0 + ring;
    }
    to_stream(&out)
}

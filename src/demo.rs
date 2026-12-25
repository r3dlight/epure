//! A made-up take to work on the interface without a host: a voice that sings four phrases over
//! a hiss, breathes before each, hisses an "s" now and then, pops once and clicks a few times.

use std::f64::consts::TAU;

struct Random(u32);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f64 / (1u32 << 24) as f64 - 0.5
    }
}

/// Two-pole resonance, in place.
fn resonate(signal: &mut [f64], frequency: f64, width: f64, sample_rate: f64) {
    let r = (-std::f64::consts::PI * width / sample_rate).exp();
    let (a1, a2) = (-2.0 * r * (TAU * frequency / sample_rate).cos(), r * r);
    let (mut y1, mut y2) = (0.0, 0.0);
    for s in signal.iter_mut() {
        let y = *s * (1.0 - r) - a1 * y1 - a2 * y2;
        (y2, y1) = (y1, y);
        *s = y;
    }
}

fn normalise(signal: &mut [f64], peak: f64) {
    let highest = signal.iter().fold(1e-12f64, |m, s| m.max(s.abs()));
    let fade = signal.len().min(1200);
    let count = signal.len();
    for (n, s) in signal.iter_mut().enumerate() {
        *s *= peak / highest * (n.min(count - 1 - n) as f64 / fade as f64).min(1.0);
    }
}

fn note(random: &mut Random, seconds: f64, pitch: f64, peak: f64, sample_rate: f64) -> Vec<f64> {
    let count = (seconds * sample_rate) as usize;
    let mut signal = vec![0.0; count];
    let mut phase = 0.0;
    for (n, s) in signal.iter_mut().enumerate() {
        let vibrato = 1.0 + 0.012 * (TAU * 5.5 * n as f64 / sample_rate).sin();
        phase += pitch * vibrato / sample_rate;
        if phase >= 1.0 {
            phase -= 1.0;
            *s = 1.0;
        }
        *s += 0.004 * random.next();
    }
    let mut sum = vec![0.0; count];
    for (frequency, width, weight) in [(650.0, 90.0, 1.0), (1150.0, 110.0, 0.6), (2700.0, 170.0, 0.25)] {
        let mut formant = signal.clone();
        resonate(&mut formant, frequency, width, sample_rate);
        for (s, f) in sum.iter_mut().zip(&formant) {
            *s += weight * f;
        }
    }
    normalise(&mut sum, peak);
    sum
}

fn hiss(random: &mut Random, seconds: f64, frequency: f64, width: f64, peak: f64, sample_rate: f64) -> Vec<f64> {
    let mut signal: Vec<f64> = (0..(seconds * sample_rate) as usize).map(|_| random.next()).collect();
    resonate(&mut signal, frequency, width, sample_rate);
    normalise(&mut signal, peak);
    signal
}

/// Some ten seconds, to be played over and over.
pub fn take(sample_rate: f64) -> Vec<f32> {
    let mut random = Random(4242);
    let mut signal: Vec<f64> = Vec::new();
    let mut clicks: Vec<usize> = Vec::new();
    let rest =
        |signal: &mut Vec<f64>, seconds: f64| signal.extend(std::iter::repeat_n(0.0, (seconds * sample_rate) as usize));
    for (phrase, pitches) in [
        [196.0, 220.0, 247.0],
        [262.0, 247.0, 220.0],
        [196.0, 247.0, 294.0],
        [262.0, 220.0, 196.0],
    ]
    .iter()
    .enumerate()
    {
        rest(&mut signal, 0.35);
        // A breath, then the phrase.
        signal.extend(hiss(
            &mut random,
            0.28 + 0.06 * phrase as f64,
            1_650.0,
            2_400.0,
            0.035,
            sample_rate,
        ));
        rest(&mut signal, 0.05);
        if phrase == 2 {
            // The phrase starts on a "p" too close to the microphone.
            let at = signal.len();
            signal.extend(note(&mut random, 0.5, pitches[0], 0.5, sample_rate));
            for n in 0..(0.1 * sample_rate) as usize {
                let time = n as f64 / sample_rate;
                signal[at + n] += 0.45 * (TAU * 62.0 * time).sin() * (-time / 0.03).exp();
            }
        } else {
            signal.extend(note(&mut random, 0.5, pitches[0], 0.5, sample_rate));
        }
        signal.extend(hiss(&mut random, 0.11, 7_200.0, 5_000.0, 0.16, sample_rate));
        signal.extend(note(&mut random, 0.45, pitches[1], 0.6, sample_rate));
        signal.extend(note(&mut random, 0.7, pitches[2], 0.4, sample_rate));
        if phrase % 2 == 1 {
            signal.extend(hiss(&mut random, 0.14, 6_500.0, 5_000.0, 0.2, sample_rate));
        }
        // The mouth clicks where they are heard: once the note has stopped.
        clicks.push(signal.len() + (0.12 * sample_rate) as usize);
        if phrase == 1 {
            clicks.push(signal.len() + (0.2 * sample_rate) as usize);
        }
        rest(&mut signal, 0.25);
    }
    // The room, and a few clicks of the mouth.
    for s in signal.iter_mut() {
        *s += 0.0025 * random.next();
    }
    for at in clicks {
        for k in 0..(0.000_4 * sample_rate) as usize {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            signal[at + k] += 0.05 * sign * (-(k as f64) / (0.000_1 * sample_rate)).exp();
        }
    }
    signal.iter().map(|s| *s as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::{kind, Cleaner, Settings};

    #[test]
    fn the_made_up_take_has_one_of_everything() {
        let rate = 48_000.0;
        let take = take(rate);
        assert!(take.iter().all(|x| x.abs() < 1.0));
        let mut cleaner = Cleaner::new(rate, 1);
        let mut found = [0usize; 6];
        let mut last = 0u8;
        // Twice over: the first pass teaches the noise.
        for _ in 0..2 {
            let mut buffer = take.clone();
            cleaner.process(
                &Settings {
                    gap_db: 20.0,
                    ..Settings::default()
                },
                &mut [&mut buffer],
                |column| {
                    for (bit, count) in found.iter_mut().enumerate() {
                        if column.kinds & (1 << bit) != 0 && last & (1 << bit) == 0 {
                            *count += 1;
                        }
                    }
                    last = column.kinds;
                },
            );
        }
        let count = |bit: u8| found[bit.trailing_zeros() as usize];
        assert!((7..=9).contains(&count(kind::BREATH)), "breaths {found:?}");
        assert!((10..=14).contains(&count(kind::SIBILANT)), "sibilants {found:?}");
        assert!((2..=3).contains(&count(kind::POP)), "pops {found:?}");
        assert!((9..=11).contains(&count(kind::CLICK)), "clicks {found:?}");
        assert!(count(kind::GAP) >= 7, "gaps {found:?}");
    }
}

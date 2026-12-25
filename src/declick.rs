//! Mouth clicks: short spikes the voice itself cannot make.
//!
//! The method is the one of audio restoration (Godsill and Rayner, "Digital Audio Restoration",
//! 1998): a linear predictor is fitted to a stretch of signal, a click shows as samples the
//! predictor gets badly wrong, and those samples are drawn again as the predictor would have
//! them, from what stands on both sides.
//!
//! A voice adds a difficulty: at each closing of the vocal folds the predictor is wrong too. Those
//! pulses come back every few milliseconds, though, where a click stands alone. So the error is
//! not compared with its average but with what the nearby milliseconds reach at their highest.

/// Samples of the delay at the size the sizes below are given for.
const DELAY: usize = 1280;
/// Stretch the predictor is fitted to, stretch examined at each step, at 44.1 and 48 kHz.
const WINDOW: usize = 2048;
const STEP: usize = 512;
/// Coefficients of the predictor.
const ORDER: usize = 32;
/// The error is cut into slices this long, and the highest value of each is kept.
const SLICE_SECONDS: f64 = 0.005;
/// A sample is compared with the highest of the slices that are not its own nor next to it: the
/// pulses of a voice down to 70 Hz fall in one of those at least, before or after, a lone click
/// in none.
const NEIGHBOURS: usize = 1;
/// Longest run of samples drawn again. Anything longer is not a click.
const LONGEST_SECONDS: f64 = 0.003;
/// Samples taken with a click before its first wrong sample and after its last, in seconds.
const BEFORE_SECONDS: f64 = 0.000_05;
const AFTER_SECONDS: f64 = 0.000_2;

pub struct Declicker {
    scale: usize,
    slice: usize,
    longest: usize,
    before: usize,
    after: usize,
    /// The last `WINDOW` samples, oldest first.
    buffer: Vec<f64>,
    /// Samples ready to leave, and how many of the current step have come in.
    ready: Vec<f64>,
    phase: usize,
    window: Vec<f64>,
    windowed: Vec<f64>,
    error: Vec<f64>,
    peaks: Vec<f64>,
    /// What an error must exceed in each slice.
    sorted: Vec<f64>,
    matrix: Vec<f64>,
    right: Vec<f64>,
    /// Clicks drawn again since `take_clicks` was last called.
    clicks: u32,
}

impl Declicker {
    /// `scale` is 1 up to 48 kHz, 2 up to 96 kHz, 4 beyond.
    pub fn new(sample_rate: f64, scale: usize) -> Self {
        let window = WINDOW * scale;
        let longest = (LONGEST_SECONDS * sample_rate).round() as usize;
        Self {
            scale,
            slice: (SLICE_SECONDS * sample_rate).round().max(8.0) as usize,
            longest,
            before: (BEFORE_SECONDS * sample_rate).round() as usize,
            after: (AFTER_SECONDS * sample_rate).round() as usize,
            buffer: vec![0.0; window],
            ready: vec![0.0; STEP * scale],
            phase: 0,
            window: (0..window)
                .map(|n| 0.5 - 0.5 * (std::f64::consts::TAU * (n as f64 + 0.5) / window as f64).cos())
                .collect(),
            windowed: vec![0.0; window],
            error: vec![0.0; window],
            peaks: Vec::with_capacity(window / 8 + 1),
            sorted: Vec::with_capacity(window / 8 + 1),
            matrix: vec![0.0; longest * longest],
            right: vec![0.0; longest],
            clicks: 0,
        }
    }

    pub fn latency(scale: usize) -> usize {
        DELAY * scale
    }

    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.ready.fill(0.0);
        self.phase = 0;
        self.clicks = 0;
    }

    pub fn take_clicks(&mut self) -> u32 {
        std::mem::take(&mut self.clicks)
    }

    /// One sample in, the sample of `latency` samples ago out. `factor` is how many times the
    /// reference an error must reach to be a click; nothing is looked for when it is `None`.
    #[inline]
    pub fn process(&mut self, x: f64, factor: Option<f64>) -> f64 {
        let step = STEP * self.scale;
        let y = self.ready[self.phase];
        let end = self.buffer.len();
        self.buffer[end - step + self.phase] = x;
        self.phase += 1;
        if self.phase == step {
            self.phase = 0;
            let from = end - DELAY * self.scale;
            if let Some(factor) = factor {
                self.repair(from, from + step, factor);
            }
            self.ready.copy_from_slice(&self.buffer[from..from + step]);
            self.buffer.copy_within(step.., 0);
        }
        y
    }

    /// Looks for clicks in `from..to` of the buffer and draws them again.
    fn repair(&mut self, from: usize, to: usize, factor: f64) {
        let size = self.buffer.len();
        for ((w, x), window) in self.windowed.iter_mut().zip(&self.buffer).zip(&self.window) {
            *w = x * window;
        }
        let mut correlation = [0.0f64; ORDER + 1];
        for (lag, r) in correlation.iter_mut().enumerate() {
            *r = self.windowed[lag..]
                .iter()
                .zip(&self.windowed)
                .map(|(a, b)| a * b)
                .sum();
        }
        // Silence, or nearly: nothing to predict from.
        if correlation[0] < 1e-12 * size as f64 {
            return;
        }
        // A trace of white noise keeps the predictor from chasing the last decimals.
        correlation[0] *= 1.0 + 1e-5;
        let Some(predictor) = levinson(&correlation) else {
            return;
        };

        for n in ORDER..size {
            let mut e = self.buffer[n];
            for (k, a) in predictor.iter().enumerate() {
                e += a * self.buffer[n - 1 - k];
            }
            self.error[n] = e.abs();
        }
        self.peaks.clear();
        for slice in self.error[ORDER..].chunks(self.slice) {
            self.peaks.push(slice.iter().fold(0.0f64, |m, e| m.max(*e)));
        }
        // For each slice, what the others reach.
        self.sorted.clear();
        for own in 0..self.peaks.len() {
            let mut highest = 0.0f64;
            for (other, peak) in self.peaks.iter().enumerate() {
                if other.abs_diff(own) > NEIGHBOURS {
                    highest = highest.max(*peak);
                }
            }
            self.sorted.push(highest * factor);
        }
        if self.sorted.iter().all(|l| *l <= 0.0) {
            return;
        }

        // Runs of wrong samples, each with a little margin, joined when they touch.
        let mut n = from;
        while n < to {
            if self.error[n] <= self.sorted[(n - ORDER) / self.slice] {
                n += 1;
                continue;
            }
            let start = n.saturating_sub(self.before).max(from);
            let mut end = n + 1;
            let mut look = n + 1;
            while look < (end + self.after + self.before).min(size - ORDER) {
                if self.error[look] > self.sorted[(look - ORDER) / self.slice] {
                    end = look + 1;
                }
                look += 1;
            }
            let end = (end + self.after).min(size - ORDER);
            if end - start <= self.longest {
                self.interpolate(start, end, &predictor);
                self.clicks += 1;
            }
            n = end;
        }
    }

    /// Draws `start..end` again so that the predictor is wrong as little as possible from
    /// `start` to `ORDER` samples past `end`: the least-squares interpolation of the book.
    fn interpolate(&mut self, start: usize, end: usize, predictor: &[f64; ORDER]) {
        let count = end - start;
        let mut full = [0.0f64; ORDER + 1];
        full[0] = 1.0;
        full[1..].copy_from_slice(predictor);
        // Correlation of the coefficients with themselves: the matrix of the system.
        let mut self_correlation = [0.0f64; ORDER + 1];
        for (lag, r) in self_correlation.iter_mut().enumerate() {
            *r = full[lag..].iter().zip(&full).map(|(a, b)| a * b).sum();
        }
        for x in &mut self.buffer[start..end] {
            *x = 0.0;
        }
        // The error left with the samples at zero, where they have a say.
        for n in start..end + ORDER {
            let mut e = 0.0;
            for (k, a) in full.iter().enumerate() {
                e += a * self.buffer[n - k];
            }
            self.error[n] = e;
        }
        for i in 0..count {
            let mut sum = 0.0;
            for (k, a) in full.iter().enumerate() {
                sum += a * self.error[start + i + k];
            }
            self.right[i] = -sum;
            for j in 0..count {
                let lag = i.abs_diff(j);
                self.matrix[i * count + j] = if lag <= ORDER { self_correlation[lag] } else { 0.0 };
            }
        }
        if cholesky_solve(&mut self.matrix[..count * count], &mut self.right[..count], count) {
            self.buffer[start..end].copy_from_slice(&self.right[..count]);
        }
        // The error of these samples is no longer the one of a click.
        for e in &mut self.error[start..end + ORDER] {
            *e = 0.0;
        }
    }
}

/// Coefficients `a` such that `x[n] + a[0] x[n-1] + … ` is as small as it gets, from the
/// correlation of the signal.
fn levinson(correlation: &[f64; ORDER + 1]) -> Option<[f64; ORDER]> {
    let mut a = [0.0f64; ORDER];
    let mut previous = [0.0f64; ORDER];
    let mut error = correlation[0];
    for i in 0..ORDER {
        let mut sum = correlation[i + 1];
        for k in 0..i {
            sum += a[k] * correlation[i - k];
        }
        let reflection = -sum / error;
        previous[..i].copy_from_slice(&a[..i]);
        for k in 0..i {
            a[k] = previous[k] + reflection * previous[i - 1 - k];
        }
        a[i] = reflection;
        error *= 1.0 - reflection * reflection;
        if error.is_nan() || error <= 0.0 {
            return None;
        }
    }
    Some(a)
}

/// Solves the symmetric positive system in place; the answer replaces `right`.
fn cholesky_solve(matrix: &mut [f64], right: &mut [f64], count: usize) -> bool {
    for i in 0..count {
        for j in 0..=i {
            let mut sum = matrix[i * count + j];
            for k in 0..j {
                sum -= matrix[i * count + k] * matrix[j * count + k];
            }
            if i == j {
                if sum.is_nan() || sum <= 0.0 {
                    return false;
                }
                matrix[i * count + i] = sum.sqrt();
            } else {
                matrix[i * count + j] = sum / matrix[j * count + j];
            }
        }
    }
    for i in 0..count {
        let mut sum = right[i];
        for k in 0..i {
            sum -= matrix[i * count + k] * right[k];
        }
        right[i] = sum / matrix[i * count + i];
    }
    for i in (0..count).rev() {
        let mut sum = right[i];
        for k in i + 1..count {
            sum -= matrix[k * count + i] * right[k];
        }
        right[i] = sum / matrix[i * count + i];
    }
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: f64 = 48_000.0;

    /// Something like a sung vowel: a pulse train through three resonances, with a little breath.
    pub(crate) fn vowel(seconds: f64, pitch: f64) -> Vec<f64> {
        let count = (seconds * RATE) as usize;
        let mut seed = 22_222u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f64 / (1u32 << 24) as f64 - 0.5
        };
        let mut source = vec![0.0; count];
        let period = RATE / pitch;
        let mut next = 0.0;
        for (n, s) in source.iter_mut().enumerate() {
            if n as f64 >= next {
                *s = 1.0;
                next += period * (1.0 + 0.01 * noise());
            }
            *s += 0.002 * noise();
        }
        let mut signal = source;
        for (frequency, width) in [(700.0, 90.0), (1200.0, 110.0), (2600.0, 160.0)] {
            let r = (-std::f64::consts::PI * width / RATE).exp();
            let (a1, a2) = (-2.0 * r * (TAU * frequency / RATE).cos(), r * r);
            let (mut y1, mut y2) = (0.0, 0.0);
            for s in signal.iter_mut() {
                let y = *s - a1 * y1 - a2 * y2;
                (y2, y1) = (y1, y);
                *s = y;
            }
        }
        let peak = signal.iter().fold(0.0f64, |m, s| m.max(s.abs()));
        // It comes and goes in 20 ms: a voice cut short is a click of its own.
        let fade = (0.02 * RATE) as usize;
        signal
            .iter()
            .enumerate()
            .map(|(n, s)| 0.3 * s / peak * (n.min(count - 1 - n) as f64 / fade as f64).min(1.0))
            .collect()
    }

    fn run(signal: &[f64], factor: Option<f64>) -> (Vec<f64>, u32) {
        let mut declicker = Declicker::new(RATE, 1);
        let delay = Declicker::latency(1);
        let mut out: Vec<f64> = signal
            .iter()
            .chain(std::iter::repeat_n(&0.0, delay))
            .map(|x| declicker.process(*x, factor))
            .collect();
        out.drain(..delay);
        (out, declicker.take_clicks())
    }

    #[test]
    fn it_only_delays_when_nothing_is_looked_for() {
        let signal = vowel(0.5, 140.0);
        let (out, clicks) = run(&signal, None);
        assert_eq!(out, signal);
        assert_eq!(clicks, 0);
    }

    #[test]
    fn a_clean_vowel_is_left_alone() {
        for pitch in [90.0, 140.0, 220.0, 440.0] {
            let signal = vowel(1.0, pitch);
            let (out, clicks) = run(&signal, Some(4.0));
            let change = out
                .iter()
                .zip(&signal)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f64, f64::max);
            assert!(clicks == 0 && change == 0.0, "{pitch} Hz: {clicks} clicks, {change}");
        }
    }

    #[test]
    fn clicks_in_a_vowel_are_found_and_drawn_again() {
        let clean = vowel(1.0, 140.0);
        let mut signal = clean.clone();
        // Five clicks of a third of a millisecond, a tenth of the level of the voice.
        let places = [7_013usize, 15_500, 22_222, 31_007, 40_100];
        for place in places {
            for k in 0..16 {
                signal[place + k] += 0.03 * (-(k as f64) / 4.0).exp() * if k % 2 == 0 { 1.0 } else { -1.0 };
            }
        }
        let (out, clicks) = run(&signal, Some(4.0));
        assert_eq!(clicks, 5);
        let before: f64 = signal.iter().zip(&clean).map(|(a, b)| (a - b) * (a - b)).sum();
        let after: f64 = out.iter().zip(&clean).map(|(a, b)| (a - b) * (a - b)).sum();
        let gain = 10.0 * (after / before).log10();
        println!("clicks: {gain:.1} dB");
        assert!(gain < -15.0, "{gain} dB");
    }

    #[test]
    fn it_stays_finite_on_silence_and_on_full_scale() {
        let mut signal = vec![0.0; 6_000];
        signal.extend(std::iter::repeat_n([1.0, -1.0], 3_000).flatten());
        signal.extend(vec![1e-30; 6_000]);
        let (out, _) = run(&signal, Some(2.5));
        assert!(out.iter().all(|x| x.is_finite()));
    }
}

//! The cleaner: what it hears in a voice, and what it does about it.
//!
//! The signal is cut into overlapping frames of some 21 ms, every 5 ms. Each frame is described
//! (how loud, how periodic, where its energy sits), and the frames wait a little under a tenth of
//! a second before they leave, so that what is decided for one of them knows what follows it:
//! a hiss that lasts is a breath, a hiss that turns into a note is a consonant.
//!
//! - **Noise** is what stays when nobody sings. Its spectrum is followed in the frames that are not
//!   voiced (minima-controlled recursive averaging, Cohen and Berdugo 2002). A band at the level
//!   of the noise is turned down by what was asked, a band that stands clear of it is not touched
//!   (the ratio of the two is the decision-directed estimate of Ephraim and Malah 1984).
//! - **Breaths** are stretches without pitch, well under the level of the voice, that are not
//!   sibilants and last.
//! - **Sibilants** have more energy above 4 kHz than under; only that part is turned down.
//! - **Pops** are bursts under 120 Hz that outweigh everything above them; only the bottom is
//!   turned down.
//! - **Gaps** are what is neither voice nor breath, away from any note.
//! - **Mouth clicks** are dealt with before all that, see [`crate::declick`].

use crate::declick::Declicker;
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f64::consts::TAU;
use std::sync::Arc;

/// What a frame was taken for; several can hold at once.
pub mod kind {
    pub const VOICE: u8 = 1;
    pub const BREATH: u8 = 2;
    pub const SIBILANT: u8 = 4;
    pub const POP: u8 = 8;
    pub const GAP: u8 = 16;
    pub const CLICK: u8 = 32;
}

/// The controls. A reduction of zero switches its part off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Corner of the low cut in hertz, zero for none.
    pub low_cut_hz: f64,
    /// Most the noise is turned down by, in decibels.
    pub noise_db: f64,
    pub breath_db: f64,
    /// Most the top of a sibilant is turned down by.
    pub sibilance_db: f64,
    /// Most the bottom of a pop is turned down by.
    pub pop_db: f64,
    /// How readily a spike is taken for a mouth click, 0 to 1; zero looks for none.
    pub click: f64,
    pub gap_db: f64,
    /// Plays what is taken off instead of what is left.
    pub delta: bool,
    pub bypass: bool,
    /// When one of two channels carries the take and the other nothing, play it on both.
    pub centre: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            low_cut_hz: 0.0,
            noise_db: 12.0,
            breath_db: 12.0,
            sibilance_db: 6.0,
            pop_db: 12.0,
            click: 0.5,
            gap_db: 0.0,
            delta: false,
            bypass: false,
            centre: true,
        }
    }
}

/// What happened over one step of 5 ms, for the display.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Column {
    /// Highest sample before and after, as they leave.
    pub input: f32,
    pub output: f32,
    pub kinds: u8,
    /// Gain on the whole band (breaths and gaps), on the top (sibilants), on the bottom (pops)
    /// and mean gain on the noise, in decibels, zero or less.
    pub gain_db: f32,
    pub sibilance_db: f32,
    pub pop_db: f32,
    pub noise_db: f32,
    /// What the detector read: level in dBFS, how periodic (0 to 1), top against middle in dB.
    pub level_db: f32,
    pub voicing: f32,
    pub tilt_db: f32,
}

/// Frames at 44.1 and 48 kHz; twice and four times that at higher rates.
const FRAME: usize = 1024;
const OVERLAP: usize = 4;
/// How long the frames wait before leaving.
const WAIT_SECONDS: f64 = 0.09;

const FLOOR_DB: f64 = -140.0;
/// Under this, in dBFS, nothing is coming in at all.
const SILENCE_DB: f64 = -120.0;
/// A frame counts as sound when it stands this far above the noise.
const ABOVE_NOISE_DB: f64 = 4.0;
/// Periodic enough to be a note, and little enough not to be.
const VOICED: f64 = 0.5;
const UNVOICED: f64 = 0.45;
/// Pitches looked for.
const PITCH_HZ: (f64, f64) = (70.0, 900.0);
/// Band the periodicity is read in.
const VOICING_BAND_HZ: (f64, f64) = (70.0, 3_000.0);

/// Bands the frames are weighed in.
const LEVEL_HZ: (f64, f64) = (80.0, 16_000.0);
const BOTTOM_HZ: (f64, f64) = (20.0, 120.0);
const MIDDLE_HZ: (f64, f64) = (200.0, 4_000.0);
const TOP_HZ: (f64, f64) = (4_000.0, 14_000.0);

/// A breath stands at least this far under the loud notes, and lasts at least this long.
const BREATH_UNDER_VOICE_DB: f64 = 12.0;
const BREATH_SECONDS: f64 = 0.07;
/// Under this length it is only a breath if its end is in sight and no note starts within
/// this long of it.
const BREATH_PLAIN_SECONDS: f64 = 0.13;
const BREATH_ATTACHED_SECONDS: f64 = 0.03;
/// And a note is what stands this far above it: a faint hum after a breath is none.
const BREATH_NOTE_ABOVE_DB: f64 = 6.0;
/// Frames that may break a breath without ending it.
const BREATH_HOLES: usize = 4;
/// A sibilant has its top this far above its middle to count fully, and half of it not at all.
const SIBILANT_TILT_DB: (f64, f64) = (-6.0, 4.0);
/// The top of a sibilant is left alone under this level against the loud notes; above, it is
/// brought back by this share of what it exceeds.
const SIBILANT_UNDER_VOICE_DB: f64 = 24.0;
const SIBILANT_SLOPE: f64 = 0.75;
/// Where the sibilant gain sets in, from none to all.
const SIBILANT_HZ: (f64, f64) = (3_000.0, 5_000.0);
/// A pop has its bottom this far above its usual, and this close under its middle at least.
const POP_ABOVE_USUAL_DB: f64 = 10.0;
const POP_UNDER_MIDDLE_DB: f64 = 6.0;
/// And it stands no further than this under the loud notes: lower, nobody hears it.
const POP_UNDER_VOICE_DB: f64 = 35.0;
/// Longest a pop lasts.
const POP_SECONDS: f64 = 0.08;
/// The bottom of a pop has come down by this much before that long.
const POP_FALLS_DB: f64 = 8.0;
/// The noise is never taken for more than this many times the least it was seen at.
const NOISE_OVER_MINIMUM: f32 = 16.0;
/// Where the pop gain acts, from all to none.
const POP_HZ: (f64, f64) = (110.0, 260.0);
/// A gap starts this long after the last note and ends this long before the next.
const GAP_HOLD_SECONDS: f64 = 0.12;
const GAP_AHEAD_SECONDS: f64 = 0.06;
/// What stands this far above the noise is not part of a gap.
const GAP_UNDER_DB: f64 = 12.0;

/// Level of the loud notes: how fast it comes down, in decibels per second.
const VOICE_FALL_DB_PER_SECOND: f64 = 2.0;
/// The quietest level heard is the quietest of this long at least, and of twice that at most.
const QUIET_WINDOW_SECONDS: f64 = 8.0;
/// A level is on the quietest when this close to it, and a periodic sound has to stay there
/// this long to be a hum.
const QUIET_NEAR_DB: f64 = 6.0;
/// Time the level is evened out over before its quietest is taken, and how far above that
/// quietest something must have been heard for it to be a floor at once.
const QUIET_EVEN_SECONDS: f64 = 0.1;
const QUIET_CONTRAST_DB: f64 = 15.0;
const QUIET_SETTLED_SECONDS: f64 = 3.0;
/// What stands this far above the quietest level is no part of the noise; what sits within it
/// is, a hum included.
const NOTE_ABOVE_QUIET_DB: f64 = 10.0;

/// The noise follower, with its constants for a frame every 8 ms as published.
const PUBLISHED_STEP_SECONDS: f64 = 0.008;
const SMOOTHING: f64 = 0.8;
const PRESENCE_SMOOTHING: f64 = 0.2;
const NOISE_SMOOTHING: f64 = 0.95;
const PRESENCE_RATIO: f32 = 5.0;
const MINIMUM_SECONDS: f64 = 1.5;
/// A channel carries the take alone when the other holds less than a thousandth of its power
/// (30 dB under), and stops doing so when the other holds ten times what it held when empty.
const LONE_FROM: f64 = 1e-3;
const LONE_UNTIL: f64 = 10.0;
/// Time over which the two channels are weighed, time for which the loudest is remembered, and
/// the time the move to the centre takes.
const SIDE_SECONDS: f64 = 1.0;
const SIDE_HELD_SECONDS: f64 = 30.0;
/// Share of its loudest above which a side is sounding.
const SIDE_SOUNDING: f64 = 0.1;
const CENTRING_SECONDS: f64 = 0.03;
/// Samples are held within this, a hundred times full scale.
const LIMIT: f32 = 100.0;
/// Signal against noise, in decibels, under which a band gets the whole reduction and above
/// which it gets none.
const CLEAR_OF_NOISE_DB: (f32, f32) = (-3.0, 9.0);
/// Weight of the last frame in the decision-directed estimate.
const DECISION_DIRECTED: f32 = 0.98;
/// Frames the noise follower takes to settle before it trusts its minimum.
const WARM_UP_FRAMES: usize = 12;

/// Time constants of the gains, in seconds: (towards less, towards more).
const BREATH_TIMES: (f64, f64) = (0.012, 0.012);
/// A breath is let go of this long before a note.
const BREATH_RELEASE_SECONDS: f64 = 0.04;
const GAP_TIMES: (f64, f64) = (0.05, 0.008);
const SIBILANT_RELEASE: f64 = 0.025;
const POP_RELEASE: f64 = 0.04;

#[derive(Clone, Copy, Default)]
struct Features {
    level_db: f64,
    bottom_db: f64,
    middle_db: f64,
    top_db: f64,
    noise_db: f64,
    quiet_db: f64,
    voice_db: f64,
    voicing: f64,
}

impl Features {
    fn sounds(&self) -> bool {
        self.level_db > self.noise_db + ABOVE_NOISE_DB
            && self.level_db > self.quiet_db + 6.0
            && self.level_db > SILENCE_DB
    }

    fn voiced(&self) -> bool {
        self.voicing >= VOICED && self.sounds()
    }

    fn tilt_db(&self) -> f64 {
        self.top_db - self.middle_db
    }

    /// From 0 to 1, how much of a sibilant this is.
    fn sibilant(&self) -> f64 {
        if !self.sounds() {
            return 0.0;
        }
        smooth_step((self.tilt_db() - SIBILANT_TILT_DB.0) / (SIBILANT_TILT_DB.1 - SIBILANT_TILT_DB.0))
    }

    fn vocal(&self) -> bool {
        self.voiced() || self.sibilant() >= 0.5
    }

    /// Could be part of a breath: sound without pitch, not a sibilant, well under the voice.
    fn breathy(&self) -> bool {
        self.sounds()
            && self.voicing < UNVOICED
            && self.sibilant() < 0.5
            && self.voice_db.is_finite()
            && self.level_db < self.voice_db - BREATH_UNDER_VOICE_DB
    }
}

fn smooth_step(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn db(power: f64) -> f64 {
    if power > 1e-14 {
        10.0 * power.log10()
    } else {
        FLOOR_DB
    }
}

/// One-pole coefficient for a time constant, per frame.
fn pole(seconds: f64, step_seconds: f64) -> f64 {
    1.0 - (-step_seconds / seconds).exp()
}

/// Second-order high-pass.
#[derive(Clone, Copy, Default)]
struct LowCut {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl LowCut {
    fn set(&mut self, frequency: f64, sample_rate: f64) {
        let w = TAU * frequency / sample_rate;
        let alpha = w.sin() / std::f64::consts::SQRT_2;
        let cos = w.cos();
        let a0 = 1.0 + alpha;
        self.b = [(1.0 + cos) / 2.0 / a0, -(1.0 + cos) / a0, (1.0 + cos) / 2.0 / a0];
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

struct Channel {
    low_cut: LowCut,
    declicker: Declicker,
    /// The last frame of samples, oldest first.
    frame: Vec<f32>,
    /// One spectrum per waiting frame.
    spectra: Vec<Vec<Complex<f32>>>,
    /// Frames being added up on their way out.
    sum: Vec<f32>,
    /// The step that is leaving.
    leaving: Vec<f32>,
    /// The untouched signal, late by as much as the cleaned one, and the same after the low cut.
    dry: Vec<f32>,
    cut: Vec<f32>,
}

pub struct Cleaner {
    sample_rate: f64,
    scale: usize,
    size: usize,
    step: usize,
    bins: usize,
    /// Frames a frame waits, and places to keep them in.
    wait: usize,
    slots: usize,
    latency: usize,
    channels: Vec<Channel>,
    /// What came into each of two channels during this step and on the whole lately, and the
    /// loudest the louder one has been.
    side_step: [f64; 2],
    side_power: [f64; 2],
    side_loudest: f64,
    /// What the empty side held when it was found empty, and for how many steps it has been.
    side_empty: f64,
    side_age: usize,
    /// The channel that carries the take while the other carries nothing.
    lone: Option<usize>,
    /// The channel played on both sides, and how far the move there has gone.
    centred_from: usize,
    centring: f32,
    phase: usize,
    dry_at: usize,
    /// Frames seen so far.
    count: u64,
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    time: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    forward_scratch: Vec<Complex<f32>>,
    inverse_scratch: Vec<Complex<f32>>,

    /// Power of each waiting frame, all channels together, and what was read in it.
    powers: Vec<Vec<f32>>,
    features: Vec<Features>,
    clicks: Vec<u32>,
    late_clicks: [u32; 4],

    // Periodicity.
    mono: Vec<f32>,
    long_window: Vec<f32>,
    long_forward: Arc<dyn RealToComplex<f32>>,
    long_inverse: Arc<dyn ComplexToReal<f32>>,
    long_time: Vec<f32>,
    long_spectrum: Vec<Complex<f32>>,
    long_scratch: Vec<Complex<f32>>,
    long_inverse_scratch: Vec<Complex<f32>>,
    /// What the window alone does to the correlation at each lag.
    window_correlation: Vec<f32>,
    lags: (usize, usize),
    voicing_bins: (usize, usize),

    // Noise.
    smoothed: Vec<f32>,
    minimum: Vec<f32>,
    candidate: Vec<f32>,
    presence: Vec<f32>,
    noise: Vec<f32>,
    since_minimum: usize,
    minimum_frames: usize,
    learned: bool,
    warm_up: usize,
    prior: Vec<f32>,
    gains: Vec<f32>,
    smoothing: f32,
    presence_smoothing: f32,
    noise_smoothing: f32,

    // Bands, as ranges of bins.
    level_bins: (usize, usize),
    bottom_bins: (usize, usize),
    middle_bins: (usize, usize),
    top_bins: (usize, usize),
    sibilant_weight: Vec<f32>,
    pop_weight: Vec<f32>,

    // What is followed from frame to frame.
    voice_db: f64,
    quiet_db: f64,
    /// Frames the quietest level has been sat on.
    quiet_steady: usize,
    quiet_candidate: f64,
    even_db: f64,
    loud_db: f64,
    quiet_since: usize,
    usual_bottom_db: f64,
    /// Frames the pop being turned down has lasted.
    pop_run: usize,
    /// Whether the two channels are each other's opposite, and what tells it.
    opposed: bool,
    together: f64,
    apart: f64,
    together_step: f64,
    apart_step: f64,
    breath_run: usize,
    breath_holes: usize,
    since_vocal: usize,
    breath_gain_db: f64,
    gap_gain_db: f64,
    sibilant_gain_db: f64,
    pop_gain_db: f64,
    /// Marks of the last frames, for the step that is leaving.
    marks: [Column; 3],
    low_cut_hz: f64,
}

impl Cleaner {
    pub fn new(sample_rate: f64, channels: usize) -> Self {
        let scale = if sample_rate < 64_000.0 {
            1
        } else if sample_rate < 128_000.0 {
            2
        } else {
            4
        };
        let size = FRAME * scale;
        let step = size / OVERLAP;
        let bins = size / 2 + 1;
        let step_seconds = step as f64 / sample_rate;
        // At the odd rates a host may try, a frame still waits for the ones that describe it.
        let wait = ((WAIT_SECONDS / step_seconds).ceil() as usize).max(OVERLAP + 2);
        let slots = wait + 1;
        let latency = Declicker::latency(scale) + size + wait * step;

        let mut planner = RealFftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let long_forward = planner.plan_fft_forward(2 * size);
        let long_inverse = planner.plan_fft_inverse(2 * size);

        let window: Vec<f32> = (0..size)
            .map(|n| ((0.5 - 0.5 * (TAU * n as f64 / size as f64).cos()).sqrt()) as f32)
            .collect();
        let long_window: Vec<f32> = (0..2 * size)
            .map(|n| (0.5 - 0.5 * (TAU * n as f64 / (2 * size) as f64).cos()) as f32)
            .collect();
        let lags = (
            ((sample_rate / PITCH_HZ.1).floor() as usize).clamp(1, size - 1),
            ((sample_rate / PITCH_HZ.0).ceil() as usize).min(size - 1),
        );
        let energy: f64 = long_window.iter().map(|w| (*w as f64) * (*w as f64)).sum();
        let window_correlation = (0..=lags.1)
            .map(|lag| {
                let sum: f64 = long_window[lag..]
                    .iter()
                    .zip(&long_window)
                    .map(|(a, b)| *a as f64 * *b as f64)
                    .sum();
                (sum / energy) as f32
            })
            .collect();

        let bin = |hz: f64, size: usize| ((hz * size as f64 / sample_rate).round() as usize).min(size / 2);
        let range = |band: (f64, f64)| {
            let from = bin(band.0, size).clamp(1, size / 2 - 1);
            (from, bin(band.1, size).max(from + 1))
        };
        let hz = |k: usize| k as f64 * sample_rate / size as f64;
        let adjust = |published: f64| published.powf(step_seconds / PUBLISHED_STEP_SECONDS) as f32;

        Self {
            sample_rate,
            scale,
            size,
            step,
            bins,
            wait,
            slots,
            latency,
            channels: (0..channels)
                .map(|_| Channel {
                    low_cut: LowCut::default(),
                    declicker: Declicker::new(sample_rate, scale),
                    frame: vec![0.0; size],
                    spectra: vec![vec![Complex::default(); bins]; slots],
                    sum: vec![0.0; size],
                    leaving: vec![0.0; step],
                    dry: vec![0.0; latency],
                    cut: vec![0.0; latency],
                })
                .collect(),
            phase: 0,
            dry_at: 0,
            side_step: [0.0; 2],
            side_power: [0.0; 2],
            side_loudest: 0.0,
            side_empty: 0.0,
            side_age: 0,
            lone: None,
            centred_from: 0,
            centring: 0.0,
            count: 0,
            window,
            time: vec![0.0; size],
            spectrum: vec![Complex::default(); bins],
            forward_scratch: forward.make_scratch_vec(),
            inverse_scratch: inverse.make_scratch_vec(),
            forward,
            inverse,
            powers: vec![vec![0.0; bins]; slots],
            features: vec![Features::default(); slots],
            clicks: vec![0; slots],
            late_clicks: [0; 4],
            mono: vec![0.0; 2 * size],
            long_window,
            long_time: vec![0.0; 2 * size],
            long_spectrum: vec![Complex::default(); size + 1],
            long_scratch: long_forward.make_scratch_vec(),
            long_inverse_scratch: long_inverse.make_scratch_vec(),
            long_forward,
            long_inverse,
            window_correlation,
            lags,
            voicing_bins: (
                bin(VOICING_BAND_HZ.0, 2 * size).max(1),
                bin(VOICING_BAND_HZ.1, 2 * size),
            ),
            smoothed: vec![0.0; bins],
            minimum: vec![0.0; bins],
            candidate: vec![0.0; bins],
            presence: vec![0.0; bins],
            noise: vec![0.0; bins],
            since_minimum: 0,
            minimum_frames: (MINIMUM_SECONDS / step_seconds).round() as usize,
            learned: false,
            warm_up: 0,
            prior: vec![0.0; bins],
            gains: vec![1.0; bins],
            smoothing: adjust(SMOOTHING),
            presence_smoothing: adjust(PRESENCE_SMOOTHING),
            noise_smoothing: adjust(NOISE_SMOOTHING),
            level_bins: range(LEVEL_HZ),
            bottom_bins: range(BOTTOM_HZ),
            middle_bins: range(MIDDLE_HZ),
            top_bins: range(TOP_HZ),
            sibilant_weight: (0..bins)
                .map(|k| smooth_step((hz(k) - SIBILANT_HZ.0) / (SIBILANT_HZ.1 - SIBILANT_HZ.0)) as f32)
                .collect(),
            pop_weight: (0..bins)
                .map(|k| 1.0 - smooth_step((hz(k) - POP_HZ.0) / (POP_HZ.1 - POP_HZ.0)) as f32)
                .collect(),
            voice_db: f64::NAN,
            quiet_db: f64::NAN,
            quiet_steady: 0,
            quiet_candidate: f64::NAN,
            even_db: f64::NAN,
            loud_db: f64::NAN,
            quiet_since: 0,
            usual_bottom_db: FLOOR_DB,
            pop_run: 0,
            opposed: false,
            together: 0.0,
            apart: 0.0,
            together_step: 0.0,
            apart_step: 0.0,
            breath_run: 0,
            breath_holes: 0,
            since_vocal: usize::MAX / 2,
            breath_gain_db: 0.0,
            gap_gain_db: 0.0,
            sibilant_gain_db: 0.0,
            pop_gain_db: 0.0,
            marks: [Column::default(); 3],
            low_cut_hz: 0.0,
        }
    }

    /// Samples the output is late by, whatever the settings.
    pub fn latency(&self) -> usize {
        self.latency
    }

    /// Seconds between two columns of the display.
    pub fn step_seconds(&self) -> f64 {
        self.step as f64 / self.sample_rate
    }

    /// Forgets everything heard, without giving any memory back: this may be asked for while
    /// the sound runs.
    pub fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.low_cut.z = [0.0; 2];
            channel.declicker.reset();
            channel.frame.fill(0.0);
            for spectrum in &mut channel.spectra {
                spectrum.fill(Complex::default());
            }
            channel.sum.fill(0.0);
            channel.leaving.fill(0.0);
            channel.dry.fill(0.0);
            channel.cut.fill(0.0);
        }
        self.phase = 0;
        self.side_step = [0.0; 2];
        self.side_power = [0.0; 2];
        self.side_loudest = 0.0;
        self.side_empty = 0.0;
        self.side_age = 0;
        self.lone = None;
        self.centred_from = 0;
        self.centring = 0.0;
        self.dry_at = 0;
        self.count = 0;
        for power in &mut self.powers {
            power.fill(0.0);
        }
        self.features.fill(Features::default());
        self.clicks.fill(0);
        self.late_clicks = [0; 4];
        self.mono.fill(0.0);
        for values in [
            &mut self.smoothed,
            &mut self.minimum,
            &mut self.candidate,
            &mut self.presence,
            &mut self.noise,
            &mut self.prior,
        ] {
            values.fill(0.0);
        }
        self.since_minimum = 0;
        self.learned = false;
        self.warm_up = 0;
        self.voice_db = f64::NAN;
        self.quiet_db = f64::NAN;
        self.quiet_steady = 0;
        self.quiet_candidate = f64::NAN;
        self.even_db = f64::NAN;
        self.loud_db = f64::NAN;
        self.quiet_since = 0;
        self.usual_bottom_db = FLOOR_DB;
        self.pop_run = 0;
        self.opposed = false;
        self.together = 0.0;
        self.apart = 0.0;
        self.together_step = 0.0;
        self.apart_step = 0.0;
        self.breath_run = 0;
        self.breath_holes = 0;
        self.since_vocal = usize::MAX / 2;
        self.breath_gain_db = 0.0;
        self.gap_gain_db = 0.0;
        self.sibilant_gain_db = 0.0;
        self.pop_gain_db = 0.0;
        self.marks = [Column::default(); 3];
    }

    /// Cleans the buffers in place. `column` is called once per step with what was done.
    pub fn process(&mut self, settings: &Settings, buffers: &mut [&mut [f32]], mut column: impl FnMut(Column)) {
        let count = buffers.first().map_or(0, |b| b.len());
        if settings.low_cut_hz != self.low_cut_hz {
            self.low_cut_hz = settings.low_cut_hz;
            for channel in &mut self.channels {
                if settings.low_cut_hz > 0.0 {
                    channel
                        .low_cut
                        .set(settings.low_cut_hz.min(0.45 * self.sample_rate), self.sample_rate);
                } else {
                    channel.low_cut = LowCut::default();
                }
            }
        }
        // From hardly any spike missed to only the plainest.
        let factor = (settings.click > 0.0 && !settings.bypass).then(|| 6.0 - 4.5 * settings.click.clamp(0.0, 1.0));
        let share = 1.0 / self.channels.len() as f32;
        let pair = self.channels.len() == 2 && buffers.len() == 2;
        let pace = (1.0 / (CENTRING_SECONDS * self.sample_rate)) as f32;
        for n in 0..count {
            let place = self.size - self.step + self.phase;
            let mut mono = 0.0;
            let mut first = 0.0f32;
            for (at, (channel, buffer)) in self.channels.iter_mut().zip(buffers.iter_mut()).enumerate() {
                let x = buffer[n];
                // Nothing a converter gives is anywhere near the limit: beyond it, the sums overflow.
                let x = if x.is_finite() { x.clamp(-LIMIT, LIMIT) } else { 0.0 };
                if at < 2 {
                    self.side_step[at] += (x as f64) * (x as f64);
                }
                let dry = std::mem::replace(&mut channel.dry[self.dry_at], x);
                let cut = if self.low_cut_hz > 0.0 {
                    channel.low_cut.process(x as f64)
                } else {
                    x as f64
                };
                // What was removed is told against what the low cut let through: against the
                // sound as it came, the turn the filter gives to the phases would be heard as
                // the voice itself.
                let filtered = std::mem::replace(&mut channel.cut[self.dry_at], cut as f32);
                let clean = channel.declicker.process(cut, factor) as f32;
                channel.frame[place] = clean;
                mono += if at == 1 && self.opposed { -clean } else { clean } * share;
                if at == 0 {
                    first = clean;
                } else if at == 1 {
                    self.together_step += ((first + clean) as f64).powi(2);
                    self.apart_step += ((first - clean) as f64).powi(2);
                }
                let wet = channel.leaving[self.phase];
                buffer[n] = if settings.bypass {
                    dry
                } else if settings.delta {
                    filtered - wet
                } else {
                    wet
                };
            }
            // A take that sits in one channel only is played on both, as a mono take would be.
            let wanted = if settings.centre && pair { self.lone } else { None };
            if wanted == Some(self.centred_from) {
                self.centring = (self.centring + pace).min(1.0);
            } else {
                self.centring = (self.centring - pace).max(0.0);
                if let (true, Some(lone)) = (self.centring == 0.0, wanted) {
                    self.centred_from = lone;
                }
            }
            if pair && self.centring > 0.0 {
                let carried = buffers[self.centred_from][n];
                let other = &mut buffers[1 - self.centred_from][n];
                *other = if self.centring < 1.0 {
                    *other + self.centring * (carried - *other)
                } else {
                    carried
                };
            }
            self.mono[2 * self.size - self.step + self.phase] = mono;
            self.dry_at = (self.dry_at + 1) % self.latency;
            self.phase += 1;
            if self.phase == self.step {
                self.phase = 0;
                self.weigh_the_sides();
                column(self.frame(settings));
            }
        }
    }

    /// Tells whether one of two channels carries the take alone. The quieter channel is set
    /// against the loudest the other has lately been, so that a pause or a soft passage, where
    /// each channel is down to its own noise, changes nothing.
    fn weigh_the_sides(&mut self) {
        if self.channels.len() != 2 {
            return;
        }
        let share = 1.0 - (-(self.step as f64) / (SIDE_SECONDS * self.sample_rate)).exp();
        // Two channels that are each other's opposite add up to nothing: the pitch is then read
        // in their difference.
        self.together += share * (std::mem::take(&mut self.together_step) - self.together);
        self.apart += share * (std::mem::take(&mut self.apart_step) - self.apart);
        if self.opposed {
            self.opposed = self.apart > 0.25 * self.together;
        } else {
            self.opposed = self.apart > 4.0 * self.together && self.apart > 0.0;
        }
        let slow = 1.0 - (-(self.step as f64) / (SIDE_HELD_SECONDS * self.sample_rate)).exp();
        for (power, step) in self.side_power.iter_mut().zip(self.side_step) {
            *power += share * (step / self.step as f64 - *power);
        }
        self.side_step = [0.0; 2];
        let (loud, faint) = match self.lone {
            Some(lone) => (lone, 1 - lone),
            None if self.side_power[0] >= self.side_power[1] => (0, 1),
            None => (1, 0),
        };
        self.side_loudest =
            self.side_power[loud].max(self.side_loudest + slow * (self.side_power[loud] - self.side_loudest));
        if self.side_loudest < 1e-12 {
            return;
        }
        match self.lone {
            // It starts while the loud side is sounding and the other is not: in a pause both
            // are down to their noise, which tells nothing.
            None => {
                let sounding = self.side_power[loud] > SIDE_SOUNDING * self.side_loudest;
                if sounding && self.side_power[faint] < LONE_FROM * self.side_power[loud] {
                    self.lone = Some(loud);
                    self.side_empty = self.side_power[faint];
                    self.side_age = 0;
                }
            }
            Some(_) => {
                // What the empty side holds is known once it has been weighed for a while.
                self.side_age = self.side_age.saturating_add(1);
                if (self.side_age * self.step) as f64 <= SIDE_SECONDS * self.sample_rate {
                    self.side_empty = self.side_empty.max(self.side_power[faint]);
                }
                // It ends when that side holds plainly more than it did, and more than what the
                // other could be leaking into it: something is being played there.
                let more = self.side_power[faint] > LONE_UNTIL * self.side_empty.max(1e-12);
                if more && self.side_power[faint] > LONE_FROM * self.side_power[loud] {
                    self.lone = None;
                    self.side_loudest = self.side_power[0].max(self.side_power[1]);
                }
            }
        }
    }

    /// The channel played on both sides, if one carries the take alone.
    pub fn lone(&self) -> Option<usize> {
        self.lone
    }

    /// A step of samples has come in: one more frame in, one out.
    fn frame(&mut self, settings: &Settings) -> Column {
        let newest = self.count;
        let slot = (newest % self.slots as u64) as usize;

        // The new frame, in each channel and all together.
        self.powers[slot].fill(0.0);
        let share = 1.0 / self.channels.len() as f32;
        let mut clicks = 0;
        for channel in &mut self.channels {
            for ((t, x), w) in self.time.iter_mut().zip(&channel.frame).zip(&self.window) {
                *t = x * w;
            }
            let _ = self.forward.process_with_scratch(
                &mut self.time,
                &mut channel.spectra[slot],
                &mut self.forward_scratch,
            );
            for (p, x) in self.powers[slot].iter_mut().zip(&channel.spectra[slot]) {
                *p += x.norm_sqr() * share;
            }
            channel.frame.copy_within(self.step.., 0);
            clicks += channel.declicker.take_clicks();
        }
        // A click drawn again now is in the samples of the next two steps, which the display
        // shows with the frames of two and three steps from now.
        self.late_clicks = [clicks, self.late_clicks[0], self.late_clicks[1], self.late_clicks[2]];
        self.clicks[slot] = self.late_clicks[2] + self.late_clicks[3];

        // The periodicity is read over two frames, whose middle is the middle of the frame of two
        // steps ago: that one can now be described.
        if newest >= 2 {
            let voicing = self.voicing();
            self.describe(newest - 2, voicing);
        }
        self.mono.copy_within(self.step.., 0);

        // The frame that has waited long enough leaves.
        let mut mark = Column::default();
        if newest >= self.wait as u64 {
            mark = self.release(newest - self.wait as u64, newest - 2, settings);
        } else {
            for channel in &mut self.channels {
                channel.leaving.fill(0.0);
            }
        }
        self.count += 1;

        // The step that leaves is the first quarter of that frame, where the frame of two steps
        // before has its middle.
        self.marks = [self.marks[1], self.marks[2], mark];
        let mut column = self.marks[0];
        for channel in &self.channels {
            for k in 0..self.step {
                let dry = channel.dry[(self.dry_at + k) % self.latency];
                column.input = column.input.max(dry.abs());
                column.output = column.output.max(channel.leaving[k].abs());
            }
        }
        if settings.bypass {
            column.output = column.input;
        }
        column
    }

    /// How periodic the last two frames of signal are, from 0 to 1.
    fn voicing(&mut self) -> f64 {
        for ((t, x), w) in self.long_time.iter_mut().zip(&self.mono).zip(&self.long_window) {
            *t = x * w;
        }
        let _ = self.long_forward.process_with_scratch(
            &mut self.long_time,
            &mut self.long_spectrum,
            &mut self.long_scratch,
        );
        for (k, x) in self.long_spectrum.iter_mut().enumerate() {
            *x = if k >= self.voicing_bins.0 && k <= self.voicing_bins.1 {
                Complex::new(x.norm_sqr(), 0.0)
            } else {
                Complex::default()
            };
        }
        let _ = self.long_inverse.process_with_scratch(
            &mut self.long_spectrum,
            &mut self.long_time,
            &mut self.long_inverse_scratch,
        );
        let zero = self.long_time[0];
        if zero <= 1e-9 {
            return 0.0;
        }
        let mut best = 0.0f32;
        for lag in self.lags.0..=self.lags.1 {
            best = best.max(self.long_time[lag] / self.window_correlation[lag]);
        }
        (best / zero).clamp(0.0, 1.0) as f64
    }

    /// Reads frame `index`, and lets the noise follower learn from it.
    fn describe(&mut self, index: u64, voicing: f64) {
        let slot = (index % self.slots as u64) as usize;
        let power = &self.powers[slot];
        // Power of a sine at full scale in one band, with this window.
        let full_scale = (self.size as f64 / 2.0) * (self.size as f64 / 2.0) / 4.0;
        let band = |range: (usize, usize)| {
            let sum: f64 = power[range.0..range.1].iter().map(|p| *p as f64).sum();
            db(sum / full_scale / 2.0)
        };
        let level_db = band(self.level_bins);
        let (bottom_db, middle_db, top_db) = (band(self.bottom_bins), band(self.middle_bins), band(self.top_bins));
        let step_seconds = self.step as f64 / self.sample_rate;

        // The quietest level heard lately: a steady hum sits on it, a note stands well above.
        // The silence of a stopped transport, or of the first frames, is not a level heard.
        // The first frames are partly made of the nothing that was there before the sound.
        let whole = (OVERLAP + Declicker::latency(self.scale).div_ceil(self.step) + 1) as u64;
        let heard = level_db > SILENCE_DB && index >= whole;
        if heard {
            // The level is evened out first: the noise of a room goes up and down by several
            // decibels from one frame to the next, and its lowest frame is no floor to stand on.
            let even = pole(QUIET_EVEN_SECONDS, step_seconds);
            self.even_db = if self.even_db.is_nan() {
                level_db
            } else {
                self.even_db + even * (level_db - self.even_db)
            };
            // The quietest of the last seconds, kept the way the noise follower keeps its minimum:
            // an odd moment far under everything else is forgotten in its turn.
            let before = self.quiet_db;
            self.quiet_since += 1;
            if self.quiet_db.is_nan() {
                (self.quiet_db, self.quiet_candidate, self.quiet_since) = (self.even_db, self.even_db, 0);
            } else if self.quiet_since as f64 * step_seconds >= QUIET_WINDOW_SECONDS {
                self.quiet_db = self.quiet_candidate.min(self.even_db);
                self.quiet_candidate = self.even_db;
                self.quiet_since = 0;
            } else {
                self.quiet_db = self.quiet_db.min(self.even_db);
                self.quiet_candidate = self.quiet_candidate.min(self.even_db);
            }
            // The loudest lately: up at once, down slowly.
            self.loud_db = if self.loud_db.is_nan() || self.even_db > self.loud_db {
                self.even_db
            } else {
                self.loud_db - VOICE_FALL_DB_PER_SECOND * step_seconds
            };
            if before.is_nan() || (self.quiet_db - before).abs() > QUIET_NEAR_DB {
                self.quiet_steady = 0;
            }
            if self.even_db < self.quiet_db + QUIET_NEAR_DB {
                // Without pitch it is settled ten times sooner: long enough not to be an "s".
                let weight = if voicing < VOICED { 10 } else { 1 };
                self.quiet_steady = (self.quiet_steady + weight).min(usize::MAX / 2);
            }
        }
        // That level is a floor once something far louder has been heard above it, once something
        // without pitch has sat on it for a moment, or once a periodic sound has stayed on it for
        // seconds, as a hum does and a note does not. Until then it may be the note a take starts
        // in the middle of, and tells nothing.
        let settled = (QUIET_SETTLED_SECONDS / step_seconds).round() as usize;
        let floor_known = self.quiet_steady >= settled || self.loud_db > self.quiet_db + QUIET_CONTRAST_DB;
        let quiet_db = if floor_known { self.quiet_db } else { FLOOR_DB };
        // The noise is learned from what sits near that floor and from nothing else: not from a
        // note, not from a consonant, a breath or a chord, whose spectrum would then be held
        // against the notes; nor from the silence of a stopped transport, which the noise would
        // not be allowed to exceed for seconds.
        if heard && level_db <= quiet_db + NOTE_ABOVE_QUIET_DB {
            self.learn(slot);
        }
        let noise: f64 = self.noise[self.level_bins.0..self.level_bins.1]
            .iter()
            .map(|p| *p as f64)
            .sum();
        let noise_db = if self.learned {
            db(noise / full_scale / 2.0)
        } else {
            FLOOR_DB
        };

        let mut features = Features {
            level_db,
            bottom_db,
            middle_db,
            top_db,
            noise_db,
            quiet_db,
            voice_db: self.voice_db,
            voicing,
        };
        // The level of the loud notes: up at once, down slowly.
        if features.voiced() {
            if self.voice_db.is_nan() || level_db > self.voice_db {
                self.voice_db = if self.voice_db.is_nan() {
                    level_db
                } else {
                    self.voice_db + 0.3 * (level_db - self.voice_db)
                };
            } else {
                self.voice_db -= VOICE_FALL_DB_PER_SECOND * step_seconds;
            }
        }
        features.voice_db = self.voice_db;
        self.features[slot] = features;
    }

    /// One frame without a note goes into the estimate of the noise.
    fn learn(&mut self, slot: usize) {
        let power = &self.powers[slot];
        let last = self.bins - 1;
        if !self.learned {
            self.learned = true;
            self.smoothed.copy_from_slice(power);
            self.noise.copy_from_slice(power);
        }
        // The first frames only settle the average: a minimum taken from one raw frame would
        // sit far too low for seconds.
        let settling = self.warm_up < WARM_UP_FRAMES;
        if settling {
            self.warm_up += 1;
        }
        self.since_minimum += 1;
        let turn = self.since_minimum >= self.minimum_frames;
        if turn {
            self.since_minimum = 0;
        }
        for k in 0..self.bins {
            let across = 0.25 * power[k.saturating_sub(1)] + 0.5 * power[k] + 0.25 * power[(k + 1).min(last)];
            let smoothed = self.smoothing * self.smoothed[k] + (1.0 - self.smoothing) * across;
            self.smoothed[k] = smoothed;
            if settling {
                self.minimum[k] = smoothed;
                self.candidate[k] = smoothed;
            } else if turn {
                self.minimum[k] = self.candidate[k].min(smoothed);
                self.candidate[k] = smoothed;
            } else {
                self.minimum[k] = self.minimum[k].min(smoothed);
                self.candidate[k] = self.candidate[k].min(smoothed);
            }
            let present = if smoothed > PRESENCE_RATIO * self.minimum[k] {
                1.0
            } else {
                0.0
            };
            let presence = self.presence_smoothing * self.presence[k] + (1.0 - self.presence_smoothing) * present;
            self.presence[k] = presence;
            // A band that has just jumped is a sound that starts (an "s", a breath), which must not
            // be learned for even one frame: the note that follows would be judged against it.
            let hold = if present > 0.0 {
                1.0
            } else {
                self.noise_smoothing + (1.0 - self.noise_smoothing) * presence
            };
            self.noise[k] = (hold * self.noise[k] + (1.0 - hold) * power[k]).min(NOISE_OVER_MINIMUM * self.minimum[k]);
        }
    }

    /// Frame `index` leaves, knowing the frames up to `known`.
    fn release(&mut self, index: u64, known: u64, settings: &Settings) -> Column {
        let slots = self.slots as u64;
        let slot = (index % slots) as usize;
        let step_seconds = self.step as f64 / self.sample_rate;
        let at = |i: u64| self.features[(i % slots) as usize];
        let this = at(index);

        // A breath is a breathy stretch that lasts: what is behind is counted, what is ahead is
        // looked at.
        let breathy = this.breathy();
        if breathy {
            // The holes it has bridged are part of its length, or that length would shrink at
            // each of them and the breath be let go of for a frame.
            self.breath_run += 1 + self.breath_holes;
            self.breath_holes = 0;
        } else if self.breath_run > 0 {
            self.breath_holes += 1;
            if self.breath_holes > BREATH_HOLES {
                self.breath_run = 0;
                self.breath_holes = 0;
            }
        }
        let mut ahead = 0;
        // The holes behind count with the ones ahead: seen from any of its frames, a breath
        // ends in the same place.
        let mut holes = self.breath_holes;
        let mut ended = holes > BREATH_HOLES;
        for i in index + 1..=known {
            if ended {
                break;
            }
            if at(i).breathy() {
                ahead = (i - index) as usize;
                holes = 0;
            } else {
                holes += 1;
                if holes > BREATH_HOLES {
                    ended = true;
                    break;
                }
            }
        }
        // A short one that runs straight into a note is the consonant that note starts with:
        // a short one is only a breath once enough of what follows it is in sight to tell.
        let last = index + ahead as u64;
        let after = (BREATH_ATTACHED_SECONDS / step_seconds).round() as u64;
        let alone = ended
            && last + after <= known
            && !(last + 1..=last + after)
                .any(|i| at(i).voiced() && at(i).level_db > at(last).level_db + BREATH_NOTE_ABOVE_DB);
        let long_enough = (BREATH_SECONDS / step_seconds).round() as usize;
        let plainly = (BREATH_PLAIN_SECONDS / step_seconds).round() as usize;
        let length = self.breath_run + self.breath_holes + ahead;
        // A frame with a pitch inside it is bridged, not turned down.
        let inside = self.breath_run > 0 && (breathy || (ahead > 0 && !this.voiced()));
        let breath = inside && (length >= plainly || (alone && length >= long_enough));
        // Before it is known for a breath it is already known for no short consonant.
        let likely = inside && length >= long_enough;
        // And it lets go before the note that follows it, not on it.
        let release = (BREATH_RELEASE_SECONDS / step_seconds).round() as u64;
        let note_next = (index + 1..=known.min(index + release))
            .any(|i| at(i).voiced() && at(i).level_db > this.level_db + BREATH_NOTE_ABOVE_DB);
        let breath_down = breath && !note_next;

        // A gap: no note for a while, none about to come, and not a breath.
        // Whatever stands well above the noise is something sung or said, a last consonant after
        // a closure for one: only what is left near the noise is a gap.
        let something = |f: &Features| f.vocal() || (f.sounds() && f.level_db > f.noise_db + GAP_UNDER_DB);
        if this.vocal() || (something(&this) && !likely) {
            self.since_vocal = 0;
        } else {
            self.since_vocal = self.since_vocal.saturating_add(1);
        }
        let look = (GAP_AHEAD_SECONDS / step_seconds).round() as u64;
        let coming = (index + 1..=known.min(index + look)).any(|i| something(&at(i)) && !at(i).breathy());
        let gap = !breath && !coming && self.since_vocal as f64 * step_seconds > GAP_HOLD_SECONDS;

        // A pop: the bottom jumps above its usual and outweighs what is above it.
        let pop_excess = (this.bottom_db
            - (this.middle_db - POP_UNDER_MIDDLE_DB).max(self.usual_bottom_db + POP_ABOVE_USUAL_DB))
        .min(this.bottom_db - this.noise_db - 15.0);
        // And it does not last: a low note that sets in has its fundamental down there too, but
        // that one is still there a moment later.
        let jumped =
            pop_excess > 0.0 && this.voice_db.is_finite() && this.bottom_db > this.voice_db - POP_UNDER_VOICE_DB;
        let longest = (POP_SECONDS / step_seconds).round() as usize;
        let falls =
            (index + 1..=known.min(index + longest as u64)).any(|i| at(i).bottom_db < this.bottom_db - POP_FALLS_DB);
        self.pop_run = if jumped { self.pop_run.saturating_add(1) } else { 0 };
        let pop = jumped && falls && self.pop_run <= longest;
        if self.usual_bottom_db <= FLOOR_DB {
            self.usual_bottom_db = this.bottom_db;
        }
        let usual = if this.bottom_db > self.usual_bottom_db {
            0.3
        } else {
            0.05
        };
        self.usual_bottom_db += pole(usual, step_seconds) * (this.bottom_db.max(FLOOR_DB) - self.usual_bottom_db);

        let sibilant = this.sibilant();
        let sibilant_excess = if this.voice_db.is_finite() {
            (this.top_db - (this.voice_db - SIBILANT_UNDER_VOICE_DB)).max(0.0) * SIBILANT_SLOPE * sibilant
        } else {
            0.0
        };

        // The gains, in decibels, each with its own way of moving.
        let follow = |state: &mut f64, target: f64, down: f64, up: f64| {
            let seconds = if target < *state { down } else { up };
            *state += pole(seconds, step_seconds) * (target - *state);
        };
        let on = !settings.bypass;
        follow(
            &mut self.breath_gain_db,
            if breath_down && on { -settings.breath_db } else { 0.0 },
            BREATH_TIMES.0,
            BREATH_TIMES.1,
        );
        follow(
            &mut self.gap_gain_db,
            if gap && on { -settings.gap_db } else { 0.0 },
            GAP_TIMES.0,
            GAP_TIMES.1,
        );
        let sibilant_target = if on {
            -sibilant_excess.min(settings.sibilance_db)
        } else {
            0.0
        };
        if sibilant_target < self.sibilant_gain_db {
            self.sibilant_gain_db = sibilant_target;
        } else {
            follow(
                &mut self.sibilant_gain_db,
                sibilant_target,
                SIBILANT_RELEASE,
                SIBILANT_RELEASE,
            );
        }
        let pop_target = if pop && on {
            -pop_excess.min(settings.pop_db)
        } else {
            0.0
        };
        if pop_target < self.pop_gain_db {
            self.pop_gain_db = pop_target;
        } else {
            follow(&mut self.pop_gain_db, pop_target, POP_RELEASE, POP_RELEASE);
        }

        // The noise. A band that stands clear of it is left exactly as it is: nothing of the voice
        // may go with the noise. A band at the level of the noise is turned down by all that was
        // asked, and the gain opens smoothly between the two.
        let floor = 10f32.powf(-(settings.noise_db as f32) / 20.0);
        let ahead = &self.powers[((index + 2) % slots) as usize];
        let denoise = on && settings.noise_db > 0.0 && self.learned;
        let mut taken = 0.0f64;
        let mut weight = 0.0f64;
        for k in 0..self.bins {
            let gain = if denoise && self.noise[k] > 1e-20 {
                let after = self.powers[slot][k] / self.noise[k];
                let before = DECISION_DIRECTED * self.prior[k] + (1.0 - DECISION_DIRECTED) * (after - 1.0).max(0.0);
                let wiener = (before / (1.0 + before)).max(floor);
                self.prior[k] = wiener * wiener * after;
                // That estimate is slow to believe a sound that starts. What is still there two
                // steps later is no spike of the noise: it is believed at once.
                let lasting = 0.5 * (after.min(ahead[k] / self.noise[k]) - 1.0);
                let over_db = 10.0 * before.max(lasting).max(1e-6).log10();
                let open =
                    smooth_step(((over_db - CLEAR_OF_NOISE_DB.0) / (CLEAR_OF_NOISE_DB.1 - CLEAR_OF_NOISE_DB.0)) as f64)
                        as f32;
                floor.powf(1.0 - open)
            } else {
                self.prior[k] = 0.0;
                1.0
            };
            if k >= self.level_bins.0 && k < self.level_bins.1 {
                taken += (gain * gain * self.powers[slot][k]) as f64;
                weight += self.powers[slot][k] as f64;
            }
            self.gains[k] = gain;
        }
        let noise_gain_db = if weight > 0.0 {
            db(taken / weight).max(-99.0)
        } else {
            0.0
        };

        let whole = self.breath_gain_db + self.gap_gain_db;
        for k in 0..self.bins {
            let extra = whole
                + self.sibilant_weight[k] as f64 * self.sibilant_gain_db
                + self.pop_weight[k] as f64 * self.pop_gain_db;
            if extra < -0.01 {
                self.gains[k] *= 10f32.powf(extra as f32 / 20.0);
            }
        }

        // Back to samples, added to the frames that overlap this one.
        let scale = 1.0 / (2.0 * self.size as f32);
        for channel in &mut self.channels {
            for ((s, x), g) in self.spectrum.iter_mut().zip(&channel.spectra[slot]).zip(&self.gains) {
                *s = x * g;
            }
            // The inverse wants a real first and last bin.
            self.spectrum[0].im = 0.0;
            self.spectrum[self.bins - 1].im = 0.0;
            let _ = self
                .inverse
                .process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.inverse_scratch);
            for ((s, t), w) in channel.sum.iter_mut().zip(&self.time).zip(&self.window) {
                *s += t * w * scale;
            }
            channel.leaving.copy_from_slice(&channel.sum[..self.step]);
            channel.sum.copy_within(self.step.., 0);
            let tail = self.size - self.step;
            channel.sum[tail..].fill(0.0);
        }

        let mut kinds = 0;
        if this.voiced() {
            kinds |= kind::VOICE;
        }
        if breath {
            kinds |= kind::BREATH;
        }
        if sibilant_excess > 0.5 {
            kinds |= kind::SIBILANT;
        }
        if pop {
            kinds |= kind::POP;
        }
        if gap {
            kinds |= kind::GAP;
        }
        if self.clicks[slot] > 0 {
            kinds |= kind::CLICK;
        }
        Column {
            input: 0.0,
            output: 0.0,
            kinds,
            gain_db: whole as f32,
            sibilance_db: self.sibilant_gain_db as f32,
            pop_db: self.pop_gain_db as f32,
            noise_db: noise_gain_db as f32,
            level_db: this.level_db as f32,
            voicing: this.voicing as f32,
            tilt_db: this.tilt_db() as f32,
        }
    }

    /// 1 up to 48 kHz, 2 up to 96 kHz, 4 beyond.
    pub fn scale(&self) -> usize {
        self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declick::tests::vowel;

    const RATE: f64 = 48_000.0;

    struct Noise(u32);

    impl Noise {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f64 / (1u32 << 24) as f64 - 0.5
        }

        /// White noise of the given level in dBFS (root mean square).
        fn white(&mut self, seconds: f64, level_db: f64) -> Vec<f64> {
            let amplitude = 10f64.powf(level_db / 20.0) * 12f64.sqrt();
            (0..(seconds * RATE) as usize)
                .map(|_| amplitude * self.next())
                .collect()
        }

        /// Noise between two frequencies, faded in and out over 15 ms.
        fn band(&mut self, seconds: f64, level_db: f64, low: f64, high: f64) -> Vec<f64> {
            let mut signal = self.white(seconds, 0.0);
            for (frequency, high_pass) in [(low, true), (low, true), (high, false), (high, false)] {
                let w = TAU * frequency / RATE;
                let (alpha, cos) = (w.sin() / std::f64::consts::SQRT_2, w.cos());
                let a0 = 1.0 + alpha;
                let b = if high_pass {
                    [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0]
                } else {
                    [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0]
                };
                let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
                for s in signal.iter_mut() {
                    let y = (b[0] * *s + b[1] * x1 + b[2] * x2 + 2.0 * cos * y1 - (1.0 - alpha) * y2) / a0;
                    (x2, x1, y2, y1) = (x1, *s, y1, y);
                    *s = y;
                }
            }
            let level = rms_db(&signal);
            let gain = 10f64.powf((level_db - level) / 20.0);
            let fade = (0.015 * RATE) as usize;
            let count = signal.len();
            signal
                .iter()
                .enumerate()
                .map(|(n, s)| s * gain * (n.min(count - 1 - n) as f64 / fade as f64).min(1.0))
                .collect()
        }
    }

    fn rms_db(signal: &[f64]) -> f64 {
        db(signal.iter().map(|s| s * s).sum::<f64>() / signal.len().max(1) as f64)
    }

    fn silence(seconds: f64) -> Vec<f64> {
        vec![0.0; (seconds * RATE) as usize]
    }

    fn add(signal: &mut [f64], other: &[f64]) {
        for (s, o) in signal.iter_mut().zip(other) {
            *s += o;
        }
    }

    /// The signal through the cleaner, the delay taken off, and the columns.
    fn clean_with(signal: &[f64], settings: &Settings, block: usize) -> (Vec<f64>, Vec<Column>) {
        let mut cleaner = Cleaner::new(RATE, 1);
        let latency = cleaner.latency();
        let mut buffer: Vec<f32> = signal
            .iter()
            .map(|s| *s as f32)
            .chain(std::iter::repeat_n(0.0, latency))
            .collect();
        let mut columns = Vec::new();
        for chunk in buffer.chunks_mut(block) {
            cleaner.process(settings, &mut [chunk], |column| columns.push(column));
        }
        let late = (latency as f64 / RATE / cleaner.step_seconds()).round() as usize;
        (
            buffer[latency..].iter().map(|s| *s as f64).collect(),
            columns.split_off(late),
        )
    }

    fn clean(signal: &[f64], settings: &Settings) -> (Vec<f64>, Vec<Column>) {
        clean_with(signal, settings, 512)
    }

    fn off() -> Settings {
        Settings {
            low_cut_hz: 0.0,
            noise_db: 0.0,
            breath_db: 0.0,
            sibilance_db: 0.0,
            pop_db: 0.0,
            click: 0.0,
            gap_db: 0.0,
            delta: false,
            bypass: false,
            centre: false,
        }
    }

    fn range(seconds: (f64, f64)) -> std::ops::Range<usize> {
        (seconds.0 * RATE) as usize..(seconds.1 * RATE) as usize
    }

    fn kinds(columns: &[Column], seconds: (f64, f64), bit: u8) -> f64 {
        let step = 256.0 / RATE;
        let picked = &columns[(seconds.0 / step) as usize..((seconds.1 / step) as usize).min(columns.len())];
        picked.iter().filter(|c| c.kinds & bit != 0).count() as f64 / picked.len() as f64
    }

    /// Two sung phrases with a second of room around them.
    fn phrases() -> Vec<f64> {
        let mut signal = silence(1.0);
        signal.extend(vowel(1.5, 180.0));
        signal.extend(silence(1.0));
        signal.extend(vowel(1.5, 220.0));
        signal.extend(silence(1.0));
        signal
    }

    #[test]
    fn with_everything_off_it_only_delays() {
        let signal = phrases();
        let (out, _) = clean(&signal, &off());
        let error: Vec<f64> = out.iter().zip(&signal).map(|(a, b)| a - b).collect();
        assert!(rms_db(&error) < rms_db(&signal) - 90.0, "{}", rms_db(&error));
        let (bypassed, _) = clean(
            &signal,
            &Settings {
                bypass: true,
                ..Settings::default()
            },
        );
        assert!(bypassed.iter().zip(&signal).all(|(a, b)| (a - b).abs() < 1e-7));
    }

    #[test]
    fn a_clean_voice_goes_through_the_default_settings_untouched() {
        let signal = phrases();
        let (out, columns) = clean(&signal, &Settings::default());
        for phrase in [(1.1, 2.4), (3.6, 4.9)] {
            let change = rms_db(&out[range(phrase)]) - rms_db(&signal[range(phrase)]);
            println!(
                "voice: {change:.3} dB, voiced {:.2}",
                kinds(&columns, phrase, kind::VOICE)
            );
            assert!(change.abs() < 0.1, "{change}");
            assert!(kinds(&columns, phrase, kind::VOICE) > 0.95);
            assert!(
                kinds(
                    &columns,
                    phrase,
                    kind::BREATH | kind::SIBILANT | kind::POP | kind::CLICK
                ) == 0.0
            );
        }
    }

    #[test]
    fn the_noise_between_the_phrases_goes_down_and_the_voice_stays() {
        // A hum is periodic, as a note is: it takes three seconds of it alone to be told from one.
        const LEAD: f64 = 3.5;
        for (name, noise) in [
            ("hiss", Noise(7).white(LEAD + 6.0, -55.0)),
            (
                "hum",
                (0..((LEAD + 6.0) * RATE) as usize)
                    .map(|n| {
                        (1..8)
                            .map(|h| 0.002 / h as f64 * (TAU * 100.0 * h as f64 * n as f64 / RATE).sin())
                            .sum()
                    })
                    .collect(),
            ),
        ] {
            let mut voice = silence(LEAD);
            voice.extend(phrases());
            let mut signal = voice.clone();
            add(&mut signal, &noise);
            let (out, _) = clean(
                &signal,
                &Settings {
                    noise_db: 12.0,
                    ..off()
                },
            );
            let gap = (LEAD + 2.9, LEAD + 3.4);
            let taken = rms_db(&out[range(gap)]) - rms_db(&signal[range(gap)]);
            let phrase = (LEAD + 3.6, LEAD + 4.9);
            let kept = rms_db(&out[range(phrase)]) - rms_db(&signal[range(phrase)]);
            // What is left of the noise under the voice: the output less the voice alone.
            let left: Vec<f64> = out[range(phrase)]
                .iter()
                .zip(&voice[range(phrase)])
                .map(|(a, b)| a - b)
                .collect();
            let under = rms_db(&left) - rms_db(&noise[range(phrase)]);
            // How much of the voice went with the noise: what was removed, set against the voice.
            let removed: Vec<f64> = out[range(phrase)]
                .iter()
                .zip(&signal[range(phrase)])
                .map(|(a, b)| b - a)
                .collect();
            let along: f64 = removed.iter().zip(&voice[range(phrase)]).map(|(r, v)| r * v).sum();
            let voice_power: f64 = voice[range(phrase)].iter().map(|v| v * v).sum();
            let gone = 20.0 * (along.abs() / voice_power).max(1e-9).log10();
            println!("{name}: voice gone with the noise {gone:.1} dB");
            assert!(gone < -55.0, "{name}: {gone}");
            println!("{name}: {taken:.1} dB in the gap, voice {kept:.2} dB, noise under the voice {under:.1} dB");
            assert!((-12.5..-10.0).contains(&taken), "{name}: {taken}");
            assert!(kept.abs() < 0.3, "{name}: {kept}");
        }
    }

    #[test]
    fn a_breath_is_turned_down_and_a_consonant_is_not() {
        let mut noise = Noise(3);
        let mut signal = phrases();
        add(&mut signal, &noise.white(6.0, -80.0));
        // A breath of 300 ms before the second phrase, 30 dB under the voice; a burst of 40 ms
        // right against the first.
        let breath = noise.band(0.3, -45.0, 500.0, 3_000.0);
        add(&mut signal[range((3.1, 3.4))], &breath);
        let burst = noise.band(0.04, -35.0, 500.0, 3_000.0);
        add(&mut signal[range((0.96, 1.0))], &burst);
        let (out, columns) = clean(
            &signal,
            &Settings {
                breath_db: 12.0,
                ..off()
            },
        );
        let taken = rms_db(&out[range((3.15, 3.35))]) - rms_db(&signal[range((3.15, 3.35))]);
        let kept = rms_db(&out[range((0.96, 1.0))]) - rms_db(&signal[range((0.96, 1.0))]);
        println!(
            "breath {taken:.1} dB, burst {kept:.2} dB, marked {:.2}",
            kinds(&columns, (3.12, 3.38), kind::BREATH)
        );
        assert!((-12.5..-10.5).contains(&taken), "{taken}");
        assert!(kept.abs() < 0.2, "{kept}");
        assert!(kinds(&columns, (3.12, 3.38), kind::BREATH) > 0.9);
        assert_eq!(kinds(&columns, (0.0, 3.0), kind::BREATH), 0.0);
        // The phrase that follows starts whole.
        let start = (3.5, 3.56);
        assert!((rms_db(&out[range(start)]) - rms_db(&signal[range(start)])).abs() < 0.5);
    }

    #[test]
    fn a_take_that_starts_inside_a_note_is_not_learned_as_noise() {
        // No room before the note: playing was started in the middle of it.
        let mut signal = vowel(2.4, 180.0);
        signal.extend(silence(1.0));
        signal.extend(vowel(1.0, 220.0));
        let seconds = signal.len() as f64 / RATE;
        add(&mut signal, &Noise(31).white(seconds, -70.0));
        for gap_db in [0.0, 20.0] {
            let (out, columns) = clean(
                &signal,
                &Settings {
                    gap_db,
                    ..Settings::default()
                },
            );
            let change = rms_db(&out[range((0.3, 2.3))]) - rms_db(&signal[range((0.3, 2.3))]);
            let voiced = kinds(&columns, (0.3, 2.3), kind::VOICE);
            println!("started inside a note, gaps {gap_db}: {change:.2} dB, voiced {voiced:.2}");
            assert!(change.abs() < 0.1 && voiced > 0.95, "{change} {voiced}");
        }
    }

    #[test]
    fn a_take_cut_inside_a_note_or_starting_on_a_consonant_keeps_its_voice() {
        // Cut without any fade, at several places of the period.
        for cut in [0.5, 0.5013, 0.7313] {
            let whole = vowel(3.0, 180.0);
            let mut signal = whole[(cut * RATE) as usize..].to_vec();
            signal.extend(silence(1.0));
            let seconds = signal.len() as f64 / RATE;
            add(&mut signal, &Noise(43).white(seconds, -70.0));
            let (out, columns) = clean(&signal, &Settings::default());
            let change = rms_db(&out[range((0.3, 2.0))]) - rms_db(&signal[range((0.3, 2.0))]);
            let voiced = kinds(&columns, (0.3, 2.0), kind::VOICE);
            println!("cut at {cut} s: {change:.2} dB, voiced {voiced:.2}");
            assert!(change.abs() < 0.1 && voiced > 0.95, "{cut}: {change} {voiced}");
        }
        // An "s" at the very start, then the note: its top is not held against the note's.
        let mut noise = Noise(45);
        let mut signal = noise.band(0.12, -30.0, 5_000.0, 11_000.0);
        signal.extend(vowel(2.5, 200.0));
        signal.extend(silence(0.5));
        let seconds = signal.len() as f64 / RATE;
        add(&mut signal, &noise.white(seconds, -70.0));
        let (out, _) = clean(
            &signal,
            &Settings {
                sibilance_db: 0.0,
                ..Settings::default()
            },
        );
        // The top of the note is weighed by its second difference.
        let top = |x: &[f64]| -> f64 {
            let d: Vec<f64> = x.windows(3).map(|w| w[2] - 2.0 * w[1] + w[0]).collect();
            rms_db(&d)
        };
        let note = (0.4, 2.4);
        let change = top(&out[range(note)]) - top(&signal[range(note)]);
        println!("after an \"s\" at the start: top of the note {change:.2} dB");
        assert!(change.abs() < 0.5, "{change}");
    }

    #[test]
    fn a_breath_before_does_not_change_what_a_consonant_is() {
        for seconds in [0.04, 0.1, 0.12] {
            let mut noise = Noise(47);
            let mut signal = phrases();
            signal.extend(vowel(1.0, 200.0));
            signal.extend(silence(0.5));
            let length = signal.len() as f64 / RATE;
            add(&mut signal, &noise.white(length, -80.0));
            // An ordinary breath before the second phrase, a consonant against the third (6 s).
            add(&mut signal[range((3.0, 3.3))], &noise.band(0.3, -45.0, 500.0, 3_000.0));
            let place = (6.0 - seconds, 6.0);
            add(&mut signal[range(place)], &noise.band(seconds, -40.0, 500.0, 3_000.0));
            let (out, _) = clean(&signal, &Settings::default());
            let kept = rms_db(&out[range(place)]) - rms_db(&signal[range(place)]);
            println!(
                "consonant of {:.0} ms after an earlier breath: {kept:.2} dB",
                seconds * 1e3
            );
            assert!(kept.abs() < 0.5, "{seconds}: {kept}");
        }
    }

    #[test]
    fn a_note_right_after_a_breath_starts_whole() {
        for before in [0.0, 0.02, 0.05] {
            let mut noise = Noise(49);
            let mut signal = phrases();
            add(&mut signal, &noise.white(6.0, -80.0));
            // The second phrase starts at 3.5 s.
            let place = (3.2 - before, 3.5 - before);
            add(&mut signal[range(place)], &noise.band(0.3, -45.0, 500.0, 3_000.0));
            let (out, _) = clean(&signal, &Settings::default());
            let start = (3.5, 3.52);
            let change = rms_db(&out[range(start)]) - rms_db(&signal[range(start)]);
            let middle = (place.0 + 0.08, place.1 - 0.08);
            let taken = rms_db(&out[range(middle)]) - rms_db(&signal[range(middle)]);
            println!(
                "breath ending {:.0} ms before the note: start of the note {change:.2} dB, breath {taken:.1} dB",
                before * 1e3
            );
            assert!(change.abs() < 1.0 && taken < -9.0, "{before}: {change} {taken}");
        }
    }

    #[test]
    fn with_the_gaps_on_the_start_of_a_breath_does_not_stand_out() {
        let mut noise = Noise(51);
        let mut signal = phrases();
        add(&mut signal, &noise.white(6.0, -70.0));
        add(
            &mut signal[range((2.95, 3.25))],
            &noise.band(0.3, -45.0, 500.0, 3_000.0),
        );
        let (out, _) = clean(
            &signal,
            &Settings {
                gap_db: 20.0,
                ..Settings::default()
            },
        );
        for from in [2.97, 2.98, 2.99, 3.0] {
            let slice = (from, from + 0.01);
            let change = rms_db(&out[range(slice)]) - rms_db(&signal[range(slice)]);
            println!("breath with the gaps on, at {from} s: {change:.1} dB");
            assert!(change < -9.0, "{from}: {change}");
        }
    }

    #[test]
    fn the_low_cut_does_not_put_the_voice_in_what_is_removed() {
        let signal = phrases();
        for low_cut_hz in [80.0, 120.0] {
            let (removed, _) = clean(
                &signal,
                &Settings {
                    low_cut_hz,
                    delta: true,
                    ..off()
                },
            );
            let against = rms_db(&removed[range((1.2, 2.3))]) - rms_db(&signal[range((1.2, 2.3))]);
            println!("low cut at {low_cut_hz} Hz: what is removed is {against:.1} dB under the voice");
            assert!(against < -80.0, "{against}");
        }
    }

    #[test]
    fn a_consonant_that_runs_into_a_note_is_no_breath() {
        for seconds in [0.06, 0.08, 0.1, 0.12] {
            let mut noise = Noise(33);
            let mut signal = phrases();
            add(&mut signal, &noise.white(6.0, -80.0));
            // Before the second phrase, which starts at 3.5 s.
            let place = (3.5 - seconds, 3.5);
            add(&mut signal[range(place)], &noise.band(seconds, -40.0, 500.0, 3_000.0));
            let (out, columns) = clean(&signal, &Settings::default());
            let kept = rms_db(&out[range(place)]) - rms_db(&signal[range(place)]);
            println!("consonant of {:.0} ms against a note: {kept:.2} dB", seconds * 1e3);
            assert!(kept.abs() < 0.5, "{seconds}: {kept}");
            assert_eq!(kinds(&columns, (3.0, 3.6), kind::BREATH), 0.0);
        }
    }

    #[test]
    fn a_last_consonant_after_a_closure_is_not_a_gap() {
        for after in [0.1, 0.15, 0.2, 0.3] {
            let mut noise = Noise(35);
            let mut signal = phrases();
            add(&mut signal, &noise.white(6.0, -75.0));
            // The first phrase ends at 2.5 s.
            let place = (2.5 + after, 2.53 + after);
            add(&mut signal[range(place)], &noise.band(0.03, -35.0, 800.0, 5_000.0));
            let (out, _) = clean(
                &signal,
                &Settings {
                    gap_db: 20.0,
                    breath_db: 0.0,
                    ..Settings::default()
                },
            );
            let kept = rms_db(&out[range(place)]) - rms_db(&signal[range(place)]);
            println!(
                "consonant {:.0} ms after the note, gaps at 20 dB: {kept:.2} dB",
                after * 1e3
            );
            // Its faded edges, near the noise, may lose a little.
            assert!(kept.abs() < 2.0, "{after}: {kept}");
        }
    }

    #[test]
    fn a_low_note_that_sets_in_is_no_pop() {
        // A hummed low note: nearly all of it in its fundamental, at 90 Hz.
        let hummed = |seconds: f64| -> Vec<f64> {
            let count = (seconds * RATE) as usize;
            (0..count)
                .map(|n| {
                    let t = n as f64 / RATE;
                    let fade = (n.min(count - 1 - n) as f64 / (0.02 * RATE)).min(1.0);
                    fade * 0.1
                        * ((TAU * 90.0 * t).sin() + 0.1 * (TAU * 180.0 * t).sin() + 0.05 * (TAU * 270.0 * t).sin())
                })
                .collect()
        };
        let mut signal = phrases();
        signal.extend(hummed(1.2));
        signal.extend(silence(0.8));
        signal.extend(hummed(1.0));
        signal.extend(silence(0.5));
        let seconds = signal.len() as f64 / RATE;
        add(&mut signal, &Noise(37).white(seconds, -75.0));
        let (out, columns) = clean(&signal, &Settings::default());
        for start in [6.0, 8.0] {
            let onset = (start, start + 0.3);
            let change = rms_db(&out[range(onset)]) - rms_db(&signal[range(onset)]);
            println!("low note at {start} s: {change:.2} dB");
            assert!(change.abs() < 0.2, "{start}: {change}");
        }
        assert_eq!(kinds(&columns, (5.9, 9.0), kind::POP), 0.0);
    }

    #[test]
    fn channels_that_are_each_other_s_opposite_still_have_a_pitch() {
        let mut signal = phrases();
        add(&mut signal, &Noise(39).white(6.0, -70.0));
        let mut cleaner = Cleaner::new(RATE, 2);
        let mut left: Vec<f32> = signal.iter().map(|s| *s as f32).collect();
        let mut right: Vec<f32> = left.iter().map(|x| -x).collect();
        let mut columns = Vec::new();
        cleaner.process(&Settings::default(), &mut [&mut left, &mut right], |column| {
            columns.push(column)
        });
        let late = cleaner.latency() as f64 / RATE;
        // The first phrase tells the channels are opposed; the second is read rightly.
        let voiced = kinds(&columns, (3.7 + late, 4.8 + late), kind::VOICE);
        assert!(voiced > 0.95, "{voiced}");
    }

    #[test]
    fn a_sample_far_beyond_full_scale_does_no_lasting_harm() {
        let mut signal = phrases();
        add(&mut signal, &Noise(41).white(6.0, -60.0));
        let mut cleaner = Cleaner::new(RATE, 1);
        let mut buffer: Vec<f32> = signal.iter().map(|s| *s as f32).collect();
        buffer.extend(std::iter::repeat_n(0.0, cleaner.latency()));
        for at in [10_000, 10_001, 10_500, 11_000] {
            buffer[at] = 3e38;
        }
        let settings = Settings {
            click: 0.0,
            ..Settings::default()
        };
        cleaner.process(&settings, &mut [&mut buffer], |_| {});
        assert!(buffer.iter().all(|x| x.is_finite()));
        // The second phrase, seconds later, is as it would have been.
        let out: Vec<f64> = buffer[cleaner.latency()..].iter().map(|x| *x as f64).collect();
        let change = rms_db(&out[range((3.7, 4.8))]) - rms_db(&signal[range((3.7, 4.8))]);
        let gap = rms_db(&out[range((5.3, 5.9))]) - rms_db(&signal[range((5.3, 5.9))]);
        println!("after samples at 3e38: voice {change:.2} dB, noise in the gap {gap:.1} dB");
        assert!(change.abs() < 0.1 && gap < -6.0, "{change} {gap}");
    }

    #[test]
    fn the_top_of_a_sibilant_is_turned_down_and_nothing_else() {
        let mut noise = Noise(5);
        let mut signal = phrases();
        // An "s" of 120 ms in the middle of the second phrase, 12 dB under the voice.
        let s = noise.band(0.12, rms_db(&signal[range((3.6, 4.9))]) - 12.0, 5_000.0, 11_000.0);
        let place = (4.2, 4.32);
        for x in &mut signal[range(place)] {
            *x *= 0.05;
        }
        add(&mut signal[range(place)], &s);
        let (out, columns) = clean(
            &signal,
            &Settings {
                sibilance_db: 6.0,
                ..off()
            },
        );
        let inside = (4.22, 4.30);
        let taken = rms_db(&out[range(inside)]) - rms_db(&signal[range(inside)]);
        let phrase = (3.6, 4.15);
        let kept = rms_db(&out[range(phrase)]) - rms_db(&signal[range(phrase)]);
        println!(
            "sibilant {taken:.1} dB, voice {kept:.3} dB, marked {:.2}",
            kinds(&columns, inside, kind::SIBILANT)
        );
        assert!((-6.3..-5.0).contains(&taken), "{taken}");
        assert!(kept.abs() < 0.05, "{kept}");
        assert!(kinds(&columns, inside, kind::SIBILANT) > 0.9);
    }

    #[test]
    fn the_bottom_of_a_pop_is_turned_down() {
        let mut signal = phrases();
        // A thump at 60 Hz that dies in 40 ms, as loud as the voice, right at the start of a phrase.
        let at = (3.5 * RATE) as usize;
        for n in 0..(0.12 * RATE) as usize {
            let time = n as f64 / RATE;
            signal[at + n] += 0.3 * (TAU * 60.0 * time).sin() * (-time / 0.04).exp();
        }
        let (out, columns) = clean(&signal, &Settings { pop_db: 12.0, ..off() });
        let place = (3.5, 3.58);
        let low = |signal: &[f64]| {
            let (mut re, mut im) = (0.0, 0.0);
            for (n, x) in signal[range(place)].iter().enumerate() {
                re += x * (TAU * 60.0 * n as f64 / RATE).cos();
                im += x * (TAU * 60.0 * n as f64 / RATE).sin();
            }
            db(re * re + im * im)
        };
        let taken = low(&out) - low(&signal);
        let phrase = (3.7, 4.9);
        let kept = rms_db(&out[range(phrase)]) - rms_db(&signal[range(phrase)]);
        println!(
            "pop {taken:.1} dB, voice {kept:.3} dB, marked {:.2}",
            kinds(&columns, place, kind::POP)
        );
        assert!(taken < -6.0, "{taken}");
        assert!(kept.abs() < 0.05, "{kept}");
        assert_eq!(kinds(&columns, (1.1, 2.4), kind::POP), 0.0);
    }

    #[test]
    fn the_gaps_go_down_and_the_phrases_start_whole() {
        let mut signal = phrases();
        add(&mut signal, &Noise(9).white(6.0, -60.0));
        let (out, columns) = clean(&signal, &Settings { gap_db: 20.0, ..off() });
        let gap = (2.9, 3.4);
        let taken = rms_db(&out[range(gap)]) - rms_db(&signal[range(gap)]);
        println!("gap {taken:.1} dB, marked {:.2}", kinds(&columns, gap, kind::GAP));
        assert!((-20.5..-19.0).contains(&taken), "{taken}");
        for phrase in [(1.0, 1.05), (1.1, 2.4), (2.44, 2.5), (3.5, 3.55), (3.6, 4.9)] {
            let kept = rms_db(&out[range(phrase)]) - rms_db(&signal[range(phrase)]);
            assert!(kept.abs() < 0.5, "{phrase:?}: {kept}");
        }
    }

    #[test]
    fn what_is_taken_off_and_what_is_left_add_up_to_what_came_in() {
        let mut signal = phrases();
        add(&mut signal, &Noise(11).white(6.0, -50.0));
        let (wet, _) = clean(
            &signal,
            &Settings {
                gap_db: 12.0,
                ..Settings::default()
            },
        );
        let (taken, _) = clean(
            &signal,
            &Settings {
                gap_db: 12.0,
                delta: true,
                ..Settings::default()
            },
        );
        let error: Vec<f64> = wet
            .iter()
            .zip(&taken)
            .zip(&signal)
            .map(|((w, t), s)| w + t - s)
            .collect();
        assert!(rms_db(&error) < -100.0, "{}", rms_db(&error));
    }

    #[test]
    fn it_does_the_same_whatever_the_size_of_the_buffers() {
        let mut signal = phrases();
        add(&mut signal, &Noise(13).white(6.0, -50.0));
        let settings = Settings {
            gap_db: 12.0,
            low_cut_hz: 80.0,
            ..Settings::default()
        };
        let (reference, _) = clean_with(&signal, &settings, 512);
        for block in [1, 37, 4096] {
            let (out, _) = clean_with(&signal, &settings, block);
            assert!(out == reference, "{block}");
        }
    }

    #[test]
    fn after_a_reset_it_does_what_a_new_one_does() {
        let mut signal = phrases();
        add(&mut signal, &Noise(21).white(6.0, -50.0));
        let settings = Settings {
            gap_db: 12.0,
            low_cut_hz: 80.0,
            ..Settings::default()
        };
        let run = |cleaner: &mut Cleaner| {
            let mut buffer: Vec<f32> = signal.iter().map(|s| *s as f32).collect();
            cleaner.process(&settings, &mut [&mut buffer], |_| {});
            buffer
        };
        let mut cleaner = Cleaner::new(RATE, 1);
        let first = run(&mut cleaner);
        cleaner.reset();
        assert!(run(&mut cleaner) == first);
    }

    #[test]
    fn both_channels_get_the_same_gains() {
        let mut signal = phrases();
        add(&mut signal, &Noise(15).white(6.0, -50.0));
        let mut cleaner = Cleaner::new(RATE, 2);
        let mut left: Vec<f32> = signal.iter().map(|s| *s as f32).collect();
        let mut right: Vec<f32> = signal.iter().map(|s| 0.5 * *s as f32).collect();
        cleaner.process(
            &Settings {
                gap_db: 12.0,
                click: 0.0,
                ..Settings::default()
            },
            &mut [&mut left, &mut right],
            |_| {},
        );
        let worst = left
            .iter()
            .zip(&right)
            .map(|(l, r)| (0.5 * l - r).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-6, "{worst}");
    }

    /// A take recorded on one input of a pair: the voice on the right, nothing but a fainter noise
    /// on the left, with a long pause in it.
    fn one_sided() -> [Vec<f32>; 2] {
        let mut right = phrases();
        right.extend(silence(5.0));
        right.extend(vowel(1.0, 200.0));
        right.extend(silence(1.0));
        let seconds = right.len() as f64 / RATE;
        add(&mut right, &Noise(21).white(seconds, -62.0));
        let left = Noise(22).white(seconds, -70.0);
        [left, right].map(|side| side.iter().map(|s| *s as f32).collect())
    }

    #[test]
    fn a_take_on_one_side_is_played_on_both() {
        let run = |centre: bool| {
            let mut cleaner = Cleaner::new(RATE, 2);
            let [mut left, mut right] = one_sided();
            let settings = Settings {
                centre,
                ..Settings::default()
            };
            for (l, r) in left.chunks_mut(480).zip(right.chunks_mut(480)) {
                cleaner.process(&settings, &mut [l, r], |_| {});
            }
            (left, right, cleaner.lone(), cleaner.latency())
        };
        let (left, right, lone, latency) = run(true);
        let (plain_left, plain_right, _, _) = run(false);
        assert_eq!(lone, Some(1));
        // The channel that carries the take is not changed by it.
        assert!(right == plain_right);
        // From the first note on, pause included, both sides play the same thing.
        let first_note = RATE as usize + latency;
        assert!(left[first_note..] == right[first_note..]);
        // Switched off, the empty side stays what it was.
        assert!(plain_left[first_note..] != plain_right[first_note..]);
    }

    #[test]
    fn one_channel_alone_is_no_one_sided_take() {
        let mut cleaner = Cleaner::new(RATE, 1);
        let mut buffer: Vec<f32> = phrases().iter().map(|s| *s as f32).collect();
        cleaner.process(&Settings::default(), &mut [&mut buffer], |_| {});
        assert_eq!(cleaner.lone(), None);
    }

    #[test]
    fn something_faint_on_the_empty_side_gets_its_side_back_and_a_long_pause_changes_nothing() {
        // Voice on the right, the left digitally silent, then a faint sound of its own there.
        for level_db in [-30.0, -45.0] {
            let mut cleaner = Cleaner::new(RATE, 2);
            let mut right: Vec<f32> = phrases().iter().chain(&phrases()).map(|s| *s as f32).collect();
            let mut left = vec![0.0f32; right.len()];
            let other = Noise(53).band(5.0, level_db, 300.0, 3_000.0);
            for (l, o) in left[(6.5 * RATE) as usize..].iter_mut().zip(&other) {
                *l = *o as f32;
            }
            let half = (6.0 * RATE) as usize;
            let bypass = Settings {
                bypass: true,
                ..Settings::default()
            };
            cleaner.process(&bypass, &mut [&mut left[..half], &mut right[..half]], |_| {});
            assert_eq!(cleaner.lone(), Some(1));
            let until = (8.0 * RATE) as usize;
            cleaner.process(&bypass, &mut [&mut left[half..until], &mut right[half..until]], |_| {});
            assert_eq!(cleaner.lone(), None, "{level_db}");
        }
        // Five minutes of pause, each side with its own noise: still centred.
        let mut cleaner = Cleaner::new(RATE, 2);
        let [mut left, mut right] = one_sided();
        let settings = Settings {
            bypass: true,
            ..Settings::default()
        };
        cleaner.process(&settings, &mut [&mut left, &mut right], |_| {});
        assert_eq!(cleaner.lone(), Some(1));
        let (mut a, mut b) = (Noise(55), Noise(56));
        for _ in 0..300 {
            let mut left: Vec<f32> = a.white(1.0, -70.0).iter().map(|s| *s as f32).collect();
            let mut right: Vec<f32> = b.white(1.0, -62.0).iter().map(|s| *s as f32).collect();
            cleaner.process(&settings, &mut [&mut left, &mut right], |_| {});
        }
        assert_eq!(cleaner.lone(), Some(1));
    }

    #[test]
    fn a_take_on_both_sides_stays_where_it_is() {
        // The same voice 25 dB lower on one side is a choice, not an empty channel.
        let run = |centre: bool| {
            let mut cleaner = Cleaner::new(RATE, 2);
            let [_, mut right] = one_sided();
            let mut left: Vec<f32> = right.iter().map(|x| 0.056 * x).collect();
            let settings = Settings {
                centre,
                ..Settings::default()
            };
            cleaner.process(&settings, &mut [&mut left, &mut right], |_| {});
            (left, right, cleaner.lone())
        };
        let (left, right, lone) = run(true);
        let (plain_left, plain_right, _) = run(false);
        assert_eq!(lone, None);
        assert!(left == plain_left && right == plain_right);
    }

    #[test]
    fn the_other_side_coming_back_ends_the_centring_without_a_jump() {
        let mut cleaner = Cleaner::new(RATE, 2);
        let [mut left, mut right] = one_sided();
        // After the long pause, the last note is on both sides.
        let from = (9.0 * RATE) as usize;
        left[from..].copy_from_slice(&right[from..]);
        let mut settings = Settings {
            bypass: true,
            ..Settings::default()
        };
        cleaner.process(&settings, &mut [&mut left[..from], &mut right[..from]], |_| {});
        assert_eq!(cleaner.lone(), Some(1));
        let (mut l, mut r) = (left[from..].to_vec(), right[from..].to_vec());
        cleaner.process(&settings, &mut [&mut l, &mut r], |_| {});
        assert_eq!(cleaner.lone(), None);
        // Switching it off while it works fades too: no step larger than the noise makes.
        let mut cleaner = Cleaner::new(RATE, 2);
        let [mut left, mut right] = one_sided();
        let (mut at, mut worst) = (0, 0.0f32);
        let mut last = 0.0f32;
        for (l, r) in left.chunks_mut(64).zip(right.chunks_mut(64)) {
            settings.centre = !(3.0..3.5).contains(&(at as f64 / RATE));
            cleaner.process(&settings, &mut [&mut *l, r], |_| {});
            for x in l.iter() {
                // Around the switch the right side holds its second note.
                if (2.9..3.7).contains(&(at as f64 / RATE)) {
                    worst = worst.max((x - last).abs());
                }
                last = *x;
                at += 1;
            }
        }
        let largest_of_the_note = right.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        println!("largest step at the switch {worst}, in the note {largest_of_the_note}");
        assert!(worst <= 1.05 * largest_of_the_note, "{worst} {largest_of_the_note}");
    }

    #[test]
    fn it_works_at_every_sample_rate_and_stays_finite() {
        // The last ones are no rate to record at, but a host may ask for them.
        for rate in [
            44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0, 1_000.0, 8_000.0, 22_050.0, 768_000.0,
        ] {
            let mut cleaner = Cleaner::new(rate, 2);
            let milliseconds = cleaner.latency() as f64 / rate * 1e3;
            if (44_100.0..=192_000.0).contains(&rate) {
                assert!((130.0..155.0).contains(&milliseconds), "{rate}: {milliseconds}");
            }
            let mut seed = Noise(17);
            let settings = Settings {
                low_cut_hz: 100.0,
                gap_db: 40.0,
                click: 1.0,
                ..Settings::default()
            };
            for amplitude in [0.0f32, 1.0, 1e6, f32::NAN, f32::INFINITY, 1e-30, 0.1] {
                let mut left: Vec<f32> = (0..20_000).map(|_| amplitude * seed.next() as f32).collect();
                let mut right = left.clone();
                cleaner.process(&settings, &mut [&mut left, &mut right], |column| {
                    assert!(column.gain_db.is_finite() && column.input.is_finite() && column.output.is_finite());
                });
                assert!(left.iter().chain(&right).all(|x| x.is_finite()), "{rate} {amplitude}");
            }
        }
    }
}

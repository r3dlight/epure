#![allow(semicolon_in_expressions_from_non_local_macros)] // nih-plug's VST3 macro
//! Épure: cleans a voice as it plays. Noise, breaths, sibilants, pops, mouth clicks and the gaps
//! between phrases each have their part, and the display shows what each takes off.

pub mod clean;
pub mod declick;
pub mod demo;
mod editor;
pub mod i18n;
pub mod scope;

use clean::{Cleaner, Settings};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use scope::Scope;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// Set by the standalone program when asked to play something into the cleaner.
pub static DEMO: AtomicBool = AtomicBool::new(false);
/// A recording to play instead of the made-up take, with its sample rate.
pub static DEMO_TAKE: OnceLock<Vec<f32>> = OnceLock::new();

/// How many seconds the display shows.
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomParam {
    #[name = "5 s"]
    Short,
    #[name = "10 s"]
    Medium,
    #[name = "20 s"]
    Long,
}

impl ZoomParam {
    pub fn seconds(self) -> f32 {
        match self {
            ZoomParam::Short => 5.0,
            ZoomParam::Medium => 10.0,
            ZoomParam::Long => 20.0,
        }
    }
}

#[derive(Params)]
pub struct EpureParams {
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,
    /// Interface language (`fr`, `en`); empty until the user chooses, in which case the system
    /// language is followed.
    #[persist = "language"]
    language: Arc<parking_lot::RwLock<String>>,

    #[id = "lowcut_on"]
    pub low_cut_on: BoolParam,
    #[id = "lowcut"]
    pub low_cut: FloatParam,
    #[id = "noise_on"]
    pub noise_on: BoolParam,
    #[id = "noise"]
    pub noise: FloatParam,
    #[id = "click_on"]
    pub click_on: BoolParam,
    #[id = "click"]
    pub click: FloatParam,
    #[id = "pop_on"]
    pub pop_on: BoolParam,
    #[id = "pop"]
    pub pop: FloatParam,
    #[id = "sibilance_on"]
    pub sibilance_on: BoolParam,
    #[id = "sibilance"]
    pub sibilance: FloatParam,
    #[id = "breath_on"]
    pub breath_on: BoolParam,
    #[id = "breath"]
    pub breath: FloatParam,
    #[id = "gap_on"]
    pub gap_on: BoolParam,
    #[id = "gap"]
    pub gap: FloatParam,
    #[id = "delta"]
    pub delta: BoolParam,
    #[id = "bypass"]
    pub bypass: BoolParam,
    #[id = "centre"]
    pub centre: BoolParam,

    /// How the display is drawn: nothing the sound depends on.
    #[id = "zoom"]
    pub zoom: EnumParam<ZoomParam>,
}

fn decibels(name: &str, default: f32, max: f32) -> FloatParam {
    // Half a decibel is as fine as these need to be.
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max })
        .with_step_size(0.5)
        .with_unit(" dB")
        .with_value_to_string(Arc::new(|value| format!("{:.1}", (value * 2.0).round() / 2.0 + 0.0)))
}

impl Default for EpureParams {
    fn default() -> Self {
        let defaults = Settings::default();
        let demo = std::env::var("EPURE_DEMO").unwrap_or_default();
        Self {
            editor_state: EguiState::from_size(editor::WIDTH, editor::HEIGHT),
            language: Arc::default(),
            low_cut_on: BoolParam::new("Low cut", false),
            low_cut: FloatParam::new(
                "Low cut frequency",
                80.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 250.0,
                    factor: FloatRange::skew_factor(-1.0),
                },
            )
            .with_step_size(1.0)
            .with_unit(" Hz")
            .with_value_to_string(Arc::new(|value| format!("{value:.0}"))),
            noise_on: BoolParam::new("Noise", true),
            noise: decibels("Noise reduction", defaults.noise_db as f32, 30.0),
            click_on: BoolParam::new("Mouth clicks", true),
            click: FloatParam::new(
                "Mouth click sensitivity",
                defaults.click as f32,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_step_size(0.01)
            .with_unit(" %")
            .with_value_to_string(Arc::new(|value| format!("{:.0}", (value * 100.0).round() + 0.0)))
            .with_string_to_value(Arc::new(|text| {
                let number: f32 = text.trim().trim_end_matches('%').trim().parse().ok()?;
                Some(number / 100.0)
            })),
            pop_on: BoolParam::new("Pops", true),
            pop: decibels("Pop reduction", defaults.pop_db as f32, 24.0),
            sibilance_on: BoolParam::new("Sibilance", true),
            sibilance: decibels("Sibilance reduction", defaults.sibilance_db as f32, 12.0),
            breath_on: BoolParam::new("Breaths", true),
            breath: decibels("Breath reduction", defaults.breath_db as f32, 30.0),
            // `EPURE_DEMO=gaps` starts the demonstration with the gaps turned down too.
            gap_on: BoolParam::new("Gaps", demo == "gaps"),
            gap: decibels("Gap reduction", 20.0, 60.0),
            delta: BoolParam::new("Listen to what is taken off", demo == "delta"),
            bypass: BoolParam::new("Bypass", demo == "bypass").make_bypass(),
            centre: BoolParam::new("Centre a one-sided take", true),
            zoom: EnumParam::new("Display length", ZoomParam::Medium).non_automatable(),
        }
    }
}

impl EpureParams {
    /// The controls as the cleaner wants them: a part that is off takes nothing.
    pub(crate) fn settings(&self) -> Settings {
        let when = |on: &BoolParam, value: &FloatParam| if on.value() { value.value() as f64 } else { 0.0 };
        Settings {
            low_cut_hz: when(&self.low_cut_on, &self.low_cut),
            noise_db: when(&self.noise_on, &self.noise),
            breath_db: when(&self.breath_on, &self.breath),
            sibilance_db: when(&self.sibilance_on, &self.sibilance),
            pop_db: when(&self.pop_on, &self.pop),
            // The bottom of the scale still looks for the plainest clicks.
            click: if self.click_on.value() {
                self.click.value().max(0.01) as f64
            } else {
                0.0
            },
            gap_db: when(&self.gap_on, &self.gap),
            delta: self.delta.value(),
            bypass: self.bypass.value(),
            centre: self.centre.value(),
        }
    }
}

pub struct Epure {
    params: Arc<EpureParams>,
    scope: Arc<Scope>,
    cleaner: Cleaner,
    channels: usize,
    sample_rate: f64,
    demo: Vec<f32>,
    demo_at: usize,
    /// `EPURE_DEMO=side` plays the demonstration on the right channel only.
    demo_on_one_side: bool,
}

impl Default for Epure {
    fn default() -> Self {
        Self {
            params: Arc::new(EpureParams::default()),
            scope: Arc::new(Scope::default()),
            cleaner: Cleaner::new(48_000.0, 2),
            channels: 2,
            sample_rate: 48_000.0,
            demo: Vec::new(),
            demo_at: 0,
            demo_on_one_side: false,
        }
    }
}

impl Plugin for Epure {
    const NAME: &'static str = "Epure";
    const VENDOR: &'static str = "r3dlight";
    const URL: &'static str = "https://github.com/r3dlight/epure";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.scope.clone())
    }

    fn initialize(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        self.sample_rate = buffer_config.sample_rate as f64;
        self.channels = audio_io_layout
            .main_output_channels
            .map_or(2, |count| count.get() as usize);
        self.cleaner = Cleaner::new(self.sample_rate, self.channels);
        self.scope.set_step(self.cleaner.step_seconds());
        // The same delay whatever is switched on: the delay of a plugin must not change while it
        // runs.
        context.set_latency_samples(self.cleaner.latency() as u32);
        if DEMO.load(Ordering::Relaxed) {
            self.demo = DEMO_TAKE.get().cloned().unwrap_or_else(|| demo::take(self.sample_rate));
            self.demo_at = 0;
            self.demo_on_one_side = std::env::var("EPURE_DEMO").is_ok_and(|demo| demo == "side");
        }
        true
    }

    fn reset(&mut self) {
        self.cleaner.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let settings = self.params.settings();
        let channels = buffer.as_slice();
        if !self.demo.is_empty() {
            for index in 0..channels.first().map_or(0, |channel| channel.len()) {
                let sample = self.demo[self.demo_at];
                self.demo_at = (self.demo_at + 1) % self.demo.len();
                let last = channels.len() - 1;
                for (at, channel) in channels.iter_mut().enumerate() {
                    channel[index] = if self.demo_on_one_side && at != last {
                        0.0
                    } else {
                        sample
                    };
                }
            }
        }
        let scope = &*self.scope;
        self.cleaner.process(&settings, channels, |column| scope.push(&column));
        scope.set_lone(self.cleaner.lone().filter(|_| settings.centre));
        // What is still waiting inside comes out after the sound has stopped.
        ProcessStatus::Tail(self.cleaner.latency() as u32)
    }
}

impl ClapPlugin for Epure {
    const CLAP_ID: &'static str = "org.r3dlight.epure";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Cleans a voice as it plays: noise, breaths, sibilance, pops, mouth clicks and the gaps between phrases");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Restoration,
        ClapFeature::Deesser,
        ClapFeature::Stereo,
        ClapFeature::Mono,
    ];
}

impl Vst3Plugin for Epure {
    const VST3_CLASS_ID: [u8; 16] = *b"EpureVoiceClean.";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Restoration];
}

// Left out when the crate is used as a library by a program that holds several plugins: each
// would otherwise define the same entry points.
#[cfg(feature = "export")]
nih_export_clap!(Epure);
#[cfg(feature = "export")]
nih_export_vst3!(Epure);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_controls_start_where_the_cleaner_does() {
        assert_eq!(EpureParams::default().settings(), Settings::default());
    }

    #[test]
    fn a_part_that_is_off_takes_nothing() {
        let params = EpureParams::default();
        // The gaps and the low cut are off until asked for, whatever their knobs say.
        assert!(params.gap.value() > 0.0 && params.low_cut.value() > 0.0);
        let settings = params.settings();
        assert_eq!((settings.gap_db, settings.low_cut_hz), (0.0, 0.0));
    }
}

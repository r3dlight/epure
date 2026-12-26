# Épure

*English · [Français](README.fr.md)*

A **real-time voice cleaner**, as a CLAP and VST3 plugin for Linux. Six parts, each with its
switch and a single knob: background noise, mouth clicks, pops, sibilants, breaths and the gaps
between phrases, plus a low cut. The display shows what comes out and, above it, what was taken
off, in the colour of the part that took it.

![The interface of Épure](docs/epure.png)

It sits on the track and works while it plays: no transfer of the take into the plugin, no
analysis beforehand. The price is a fixed delay of 139 ms at 48 kHz, which the host makes up for.

## Status

Épure is brand new: this is its first version, and **nobody has listened to it yet**. All that
follows was checked by measurement only.

- By the automatic tests, on built signals (a synthetic voice, filtered noises): what each part
  takes off and what it leaves (table below), exact reconstruction with everything off, the
  delay, the bypass, listening to what is removed, independence from the buffer size, both
  channels treated alike, the centring of a one-sided take, every sample rate, invalid samples.
- On four real takes of a sung voice (48 kHz, 24 bits): the breaths, sibilants and gaps found are
  plausible in number and in length. On one of them, measured band by band, the notes are left
  alone (0.0 dB of change from 150 Hz to 1.5 kHz over the sung passages, 0.5 to 0.9 dB above
  1.5 kHz, where the sibilant and noise parts act). Nobody has checked by ear that each mark
  falls on the right sound.
- The interface, on captures of the standalone program, in French and in English.
- The CLAP plugin passes clap-validator (see [Validation](#validation)), including as a debug
  build, where any memory allocation while processing aborts the program.

| Measured on built signals | Setting | Result |
|---|---|---|
| Hiss at −55 dBFS between two phrases | Noise 12 dB | −11.9 dB in the gap, −7 dB under the voice, voice at 0.0 dB |
| Hum (100 Hz and harmonics) | Noise 12 dB | −12.0 dB in the gap, voice at 0.0 dB |
| Breath of 300 ms, 30 dB under the voice | Breaths 12 dB | −11.7 dB; a breathy consonant of 60 to 120 ms right against a note: 0.0 dB |
| "s" of 120 ms, 12 dB under the voice | Sibilance 6 dB | −5.4 dB on the "s", voice at 0.0 dB |
| Thump at 60 Hz at the start of a phrase | Pops 12 dB | −9.1 dB at 60 Hz, voice at 0.0 dB; a low note hummed at 90 Hz: 0.0 dB |
| Five clicks of 0.3 ms in a vowel | Clicks 50 % | five found, repaired to −23 dB; none on a clean vowel from 90 to 440 Hz |
| Breathy consonant against a note, after a breath | default settings | 0.0 dB; a note right after a breath: its start at −0.1 dB |
| Take cut sharp inside a note, or starting with an "s" | default settings | note at 0.0 dB |
| One-sided take, then a faint sound (−45 dBFS) on the other side | Centre | centred from the first note on, also after five minutes of pause; each back in its place within 1.5 s |
| Noisy gap between two phrases | Gaps 20 dB | −20.0 dB; starts and ends of phrases within 0.5 dB; a last consonant 100 to 300 ms after the note: less than 1.5 dB |
| Playback started in the middle of a note | default settings | note at 0.0 dB (it is not taken for noise) |
| Creaky voice, pulses at 25 to 60 Hz | Clicks 50 % | 2 false detections at most, at the very start |

### What Épure does not do

- **Remove the reverberation of the room**, or a noise that keeps changing (traffic, people
  talking behind). A noise has to last to be learned.
- **Level the voice.** No gain is added anywhere: Épure only takes off.
- **Repair a clipped take**, or rebuild highs or lows that are not there.
- **Edit by hand**: a breath or a click cannot be picked and set one at a time.

## The seven parts

In the order the sound goes through them. The title of each card is its switch.

| Part | Knob | What it does |
|---|---|---|
| **Low cut** (off at first) | Frequency, 20 to 250 Hz | Cuts under the chosen frequency, at 12 dB per octave. |
| **Clicks** | Sensitivity, 0 to 100 % | Tongue and lip smacks, up to 3 ms. They are found because a voice cannot make them, then drawn again from what surrounds them. Too high, and the attacks of consonants get softened. |
| **Noise** | Reduction, 0 to 30 dB | The spectrum of the noise is learned all along between the notes. A band at the level of the noise is turned down by the chosen value; a band that exceeds it by 9 dB or more is not touched at all, so that nothing of the voice goes with the noise. It takes a pause to learn it: less than a second for a hiss, three for a hum. |
| **Pops** | Reduction, 0 to 24 dB | When the bottom of the spectrum (under 120 Hz) jumps above its usual, outweighs the rest and falls back within 80 ms, it is turned down for as long as the blow lasts. A low note, whose bottom lasts, is not touched. Nothing is touched above 260 Hz. |
| **Sibilance** | Reduction, 0 to 12 dB | A sound whose top (above 4 kHz) weighs about as much as its middle or more (from 6 dB under it, fully at 4 dB above). Only the top is turned down, gradually from 3 kHz up, the more so as the sibilant is loud against the notes. |
| **Breaths** | Reduction, 0 to 30 dB | A sound without pitch, at least 12 dB under the loud notes, that is not a sibilant and lasts at least 70 ms. If it lasts less than 130 ms and a note follows it at once, it is the consonant of that note: it is not touched. Turned down, not cut. |
| **Gaps** (off at first) | Reduction, 0 to 60 dB | What is left near the background noise, more than 120 ms after the last note and 60 ms before the next. What stands 12 dB above the noise (a last consonant, for one) is not part of it, and neither are breaths: they keep their own setting. |

At the top: **Hear what is removed** plays what is taken off instead of what is left (if the
voice can be recognised in it, it is too much; what the low cut takes is not in it, because a
filter also shifts the phases and would let the whole voice be heard); **Centre** plays on both sides a take that is on
one side only (see below); **Bypass** lets the sound through without cleaning it, with the same
delay; **Freeze** stops the scrolling; **5 s / 10 s / 20 s** chooses the length shown.

### A take on one side only

A microphone recorded on one input of a stereo pair gives a track with the voice in one channel
and nothing in the other: it comes out of one speaker only. With **Centre** (on at first), Épure
notices it and plays the channel that carries the take on both outputs, at the same level, as a
mono track would. A note at the bottom of the display says so.

- A channel is held to be empty when it stays 30 dB under the other while that one is sounding.
  This is decided on the way in, as a rule before the first note comes out; if the voice is only
  just those 30 dB above, the start of the first note may come out on one side. It holds through
  the pauses, however long.
- When the other channel starts to carry something (ten times what it held when empty, and more
  than the first could be leaking into it), each goes back to its place within a second and a
  half, in a 30 ms fade. A sound that stays more than 30 dB under the voice while it sounds is
  held to be a leak and stays covered.
- A take that is on both sides within 30 dB of each other is never touched.
- The channel that carries the take is not changed, and no gain is added. The voice sounds louder
  only because it comes out of both speakers.
- Bypass keeps the centring, so that the comparison is made in the same place. To hear the track
  as it is, switch Centre off.

Recording in mono is still the better way: in Bitwig, pick the input of the microphone alone
rather than the stereo pair.

### The display

- Bright, the level of what comes out, in decibels.
- Above it, in colour, what was taken off at that moment: sea green for the noise, pink for a
  click, orange for a pop, yellow for a sibilant, violet for a breath, grey for a gap. These are
  the colours of the cards.
- At the very top, four rows of marks show the breaths, sibilants, pops and clicks recognised,
  whether they are turned down or not (clicks are only looked for while their part is on).
- In each card: the reduction right now, and how many times the part found something in what is
  shown.

## How it works

The sound is cut into overlapping frames of 21 ms, one every 5 ms. Each frame is described: its
level, how periodic it is (a note is periodic, a hiss is not), how its energy is shared between
the bottom, the middle and the top. The frames wait 90 ms before they leave, so that what is
decided for one of them knows what follows: a hiss that lasts is a breath, a hiss that turns into
a note is a consonant. Most of the delay comes from there.

- **Noise**: the spectrum of the noise is followed by minima-controlled recursive averaging
  (I. Cohen and B. Berdugo, *Noise estimation by minima controlled recursive averaging for robust
  speech enhancement*, IEEE Signal Processing Letters, 2002), restricted here to the frames
  without a note so that a held note is never taken for noise; the signal-to-noise ratio of each
  band comes from the decision-directed estimate (Y. Ephraim and D. Malah, *Speech enhancement
  using a minimum mean-square error short-time spectral amplitude estimator*, IEEE Trans. ASSP,
  1984), which avoids "musical" noise. The gain is not Wiener's, which takes a little off
  everything that is not far above the noise: it is the reduction asked for under −3 dB of
  signal-to-noise ratio, nothing at all above +9 dB, and moves smoothly from one to the other. On
  the test takes, what is removed during the notes is thus at the same level as what is removed
  in the gaps.
- **Clicks**: detection by the error of a linear predictor and least-squares interpolation
  (S. Godsill and P. Rayner, *Digital Audio Restoration*, Springer, 1998). A voice adds a
  difficulty: the predictor is wrong at each closing of the vocal folds too. So the error is
  compared with what the nearby milliseconds reach, where those pulses come back and a click
  stands alone.
- **Breaths**: the durations come from T. Nakano, J. Ogata, M. Goto and Y. Hiraga, *Analysis and
  Automatic Detection of Breath Sounds in Unaccompanied Singing Voice* (ICMPC 2008): 1488 sung
  breaths, from 50 ms to 1.2 s, with a spectral peak around 1.6 to 1.7 kHz. The detection itself
  is made of simple rules, not of the statistical model of that paper.
- **Sibilants, pops, gaps**: rules written for Épure from the descriptors above.

### Why not a neural network

Commercial cleaners use them. The best open model found, DeepFilterNet 3 (H. Schröter et al.,
2023, MIT/Apache licence), was tried: it runs at 2 % of a core, but it is trained on speech. On a
take of a sung voice it took 4 dB off the notes on average, and up to 20 dB off some. It was set
aside. The methods kept remove fewer things (no reverberation, no changing noises) but leave the
notes alone.

## Known limits

- **Delay**: 6656 samples at 48 kHz (139 ms) and 6400 at 44.1 kHz (145 ms); twice that at 96 and
  88.2 kHz, four times at 192 and 176.4 kHz, which is always 139 or 145 ms. It never changes
  while playing. Épure is therefore not for headphone monitoring while recording.
- **The noise is learned by listening**, from what stays near the quietest level of the last
  seconds: a hiss in about a second of pause, a hum (periodic, as a note is) in three seconds,
  during which it is shown as voice. A noise that rises at once and stays takes some fifteen
  seconds to be taken up. On a take without any pause, nothing is learned.
- **On the real test takes**, for 12 dB asked, the quietest tenth of the take goes down by 4 to
  8 dB: the floor of a room moves, and only the bands at the level of the learned noise get the
  whole reduction.
- **Épure is made for a voice alone.** On an instrument that never stops (a strummed guitar), its
  quietest moments are taken for the noise, its short low notes for pops and the ends of its
  notes for breaths: measured on a guitar take, what is removed comes at times within 3 dB of
  the sound.
- **A breath hardly louder than the background noise** (less than 4 dB above the learned noise,
  or 6 dB above the quietest level) is not recognised
  as one; the Noise part turns it down.
- **A breathy consonant** ("h", a dull "f") of more than 70 ms away from a note, or of more than
  130 ms right against a note, may be taken for a breath. So may a whispered voice.
- **The start of a breath** is only turned down once the breath is recognised: about the first
  50 milliseconds stay as they are (with the Gaps on, they are turned down as a gap is), and a
  breath shorter than 130 ms is only turned down towards its end. A breath is let go of 40 ms
  before the note that follows it, so that the note starts whole.
- **Pops**: a low blow that lasts more than 80 ms, or that a low note follows without the bottom
  falling back, is not turned down. The other way round, a very short low syllable (under 80 ms,
  around 100 Hz, nearly all of it in its fundamental) is taken for a pop.
- **A take that starts in the middle of a note held for more than 3 s** without the least
  silence: the note ends up taken for a hum, until the first pause.
- **A periodic sound in the gaps** (headphone spill, a neighbouring instrument) counts as a note:
  the gaps do not close on it.
- **Clicks in a loud note**: they are only redrawn if they plainly exceed the pulses of the
  voice. The ones that are heard are mostly between the words, where they are found. A click that
  follows a louder one within 60 ms may be missed: that is the price of leaving a creaky voice
  alone.
- **Stereo**: both channels get the same gains, worked out from their sum; only the clicks are
  repaired channel by channel. When the host
  resets the plugin (as it may when playback starts again), the centring of a one-sided take is
  decided again at the first note.
- **Processor use**: 1.6 % of a core in stereo at 48 kHz on the development machine.

## Installing

You need Rust (1.88 or later) and, on Linux, the development packages of X11, XCB, OpenGL, ALSA
and JACK.

```sh
cargo xtask bundle epure --release
cp packaging/install.sh target/bundled/
target/bundled/install.sh          # the CLAP plugin, into ~/.clap
target/bundled/install.sh vst3     # or the VST3 plugin, into ~/.vst3
```

Install only one of the two formats, or the host will list the plugin twice.

To look at the interface without a host, with a made-up take playing over and over:

```sh
EPURE_DEMO=1 cargo run --release -- --backend dummy
EPURE_TAKE=my-take.wav cargo run --release -- --backend dummy   # or a real take at 48 kHz
```

To clean a file and read what was found:

```sh
cargo run --release --example render -- take.wav clean.wav breath=12 gap=20 verbose=1
```

## Validation

```sh
cargo test --lib
clap-validator validate target/bundled/Epure.clap --only-failed \
  --exclude 'state-(invalid-random|reproducibility)'
```

Two families of clap-validator tests are left out, for reasons that lie in nih-plug and not in
Épure: `state-invalid-random` (nih-plug allocates whatever length a damaged state announces) and
`state-reproducibility-*` (since July 2026 the validator wants a parameter rescan after a state
is loaded, which nih-plug does not ask for).

## Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request. On Linux x86-64 it checks the
formatting and the lints, runs the tests, bundles the plugins, validates the CLAP build with
clap-validator and uploads an archive with both plugins, the installation script, the licence and
the READMEs. On Windows x86-64 it runs the tests, bundles, validates and uploads a zip archive, which holds
`install.bat`: double-clicking it copies the CLAP plugin to `%LOCALAPPDATA%\Programs\Common\CLAP`,
the folder of the current user, without administrator rights (`install.bat vst3` for the VST3
plugin, `install.bat uninstall` to remove both). **Nobody has run the Windows build in a host, and
that script has never been run on a Windows machine.** Pushing a tag such as `v0.1.0`, which must match the version in
`Cargo.toml`, also publishes a release with these archives and their checksums. The Linux build
decides: if Windows fails, the release goes out without its archive. macOS is not built.

## To do

- Listen: that comes first, on sung and spoken voices.
- Refine the detection thresholds from that listening.
- A manual, like Relief's.

## Licence

GPL-3.0-or-later. Épure is built with [nih-plug](https://github.com/robbert-vdh/nih-plug) (ISC),
[egui](https://github.com/emilk/egui) (MIT/Apache-2.0) and
[RealFFT](https://github.com/HEnquist/realfft) (MIT).

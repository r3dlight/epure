//! Interface texts, in French and in English.
//!
//! To add a language: a variant in [`Lang`], its code in `ALL`, `code()` and `strings()`, then a
//! translated [`Strings`] constant. The compiler flags any missing text.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Fr, Lang::En];

    /// Code saved with the plugin state and shown on the language button.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
        }
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Lang::Fr => &FR,
            Lang::En => &EN,
        }
    }

    /// The next language, for the button that cycles through them.
    pub fn next(self) -> Lang {
        let index = Self::ALL.iter().position(|&lang| lang == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    /// Recognises a code or a locale (`fr`, `fr_FR.UTF-8`, `en-GB`…).
    pub fn from_locale(locale: &str) -> Option<Lang> {
        let prefix = locale.get(..2)?.to_ascii_lowercase();
        Self::ALL.into_iter().find(|lang| lang.code() == prefix)
    }

    /// System language from `LC_ALL`, `LC_MESSAGES` then `LANG`; English by default.
    pub fn system() -> Lang {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.is_empty())
            .and_then(|value| Self::from_locale(&value))
            .unwrap_or(Lang::En)
    }

    /// The saved setting is empty until the user chooses: the system is followed.
    pub fn from_setting(setting: &str) -> Lang {
        Self::from_locale(setting).unwrap_or_else(Self::system)
    }
}

pub struct Strings {
    pub subtitle: &'static str,
    /// Names of the seven parts, in the order of the cards, then what each does.
    pub parts: [&'static str; 7],
    pub part_tips: [&'static str; 7],
    /// What the knob of each part sets.
    pub knobs: [&'static str; 7],
    pub knob_tips: [&'static str; 7],
    pub on_tip: &'static str,
    /// Written in a card: how many were found in what is shown.
    pub found: &'static str,
    pub zoom_tip: &'static str,
    pub freeze: &'static str,
    pub freeze_tip: &'static str,
    pub delta: &'static str,
    pub delta_tip: &'static str,
    pub bypass: &'static str,
    pub centre: &'static str,
    pub centre_tip: &'static str,
    /// Said while a take that sits on the left, or on the right, is played on both sides.
    pub centred: [&'static str; 2],
    pub bypass_tip: &'static str,
    pub language_tip: &'static str,
    /// Written across the display.
    pub listening_to_delta: &'static str,
    pub bypassed: &'static str,
    pub no_sound: &'static str,
    pub scope_tip: &'static str,
    pub hints: &'static str,
}

const FR: Strings = Strings {
    subtitle: "nettoyage de voix",
    parts: ["COUPE-BAS", "BRUIT", "CLICS", "PLOSIVES", "SIFFLANTES", "RESPIRATIONS", "SILENCES"],
    part_tips: [
        "Coupe ce qui est sous la fréquence choisie, à 12 dB par octave : ronflements, chocs sur le pied de micro.",
        "Le bruit de fond : souffle, ventilation, ronflette. Son spectre est appris entre les notes. Une bande au niveau du bruit est baissée ; une bande qui le dépasse nettement n'est pas touchée du tout.",
        "Les clics de bouche : claquements de langue et de lèvres, quelques millièmes de seconde. Ils sont retrouvés parce que la voix ne peut pas les produire, et redessinés d'après ce qui les entoure.",
        "Les plosives : le souffle d'un « p » ou d'un « b » qui frappe la capsule. Seul le bas du spectre est baissé, le temps du coup.",
        "Les sifflantes : « s », « ch », « z ». Seul le haut du spectre est baissé, et d'autant plus que la sifflante est forte par rapport à la voix.",
        "Les respirations entre les phrases : baissées, pas coupées. Une consonne soufflée collée à une note n'en est pas une.",
        "Ce qui reste entre les phrases, loin de toute note. Les respirations n'en font pas partie : elles ont leur propre réglage.",
    ],
    knobs: ["Fréquence", "Réduction", "Sensibilité", "Réduction", "Réduction", "Réduction", "Réduction"],
    knob_tips: [
        "Fréquence sous laquelle le son est coupé.",
        "De combien le bruit est baissé, au plus. 12 dB s'entendent nettement sans artefact ; au-delà, écoutez ce qui est retiré.",
        "À quel point une pointe est vite prise pour un clic. Trop haut, des attaques de consonnes sont adoucies.",
        "De combien le bas d'une plosive est baissé, au plus.",
        "De combien le haut d'une sifflante est baissé, au plus.",
        "De combien une respiration est baissée.",
        "De combien les silences sont baissés.",
    ],
    on_tip: "Cliquer pour mettre en ou hors service.",
    found: "×{count}",
    zoom_tip: "Durée affichée.",
    freeze: "Figer",
    freeze_tip: "Arrête le défilement pour regarder de près. Le son continue.",
    delta: "Écouter le retiré",
    delta_tip: "Fait entendre ce qui est retiré au lieu de ce qui reste : si on y reconnaît la voix, c'est trop.",
    bypass: "Bypass",
    bypass_tip: "Laisse passer le son sans le nettoyer, avec le même retard, pour comparer.",
    centre: "Centrer",
    centre_tip: "Quand un seul des deux canaux porte la prise et que l'autre est vide (micro enregistré sur une entrée d'une paire stéréo), elle est jouée sur les deux, au même niveau. Une prise présente des deux côtés n'est pas touchée.",
    centred: ["Prise à gauche seulement : jouée des deux côtés", "Prise à droite seulement : jouée des deux côtés"],
    language_tip: "Langue de l'interface",
    listening_to_delta: "On entend ce qui est retiré",
    bypassed: "Hors service",
    no_sound: "En attente de son",
    scope_tip: "En clair, ce qui sort. Au-dessus, en couleur, ce qui a été retiré : chaque couleur est celle d'une des parties ci-dessous. Les marques du haut situent ce qui a été reconnu.",
    hints: "Glisser pour régler · Maj pour un réglage fin · double-clic pour la valeur d'origine · molette",
};

const EN: Strings = Strings {
    subtitle: "voice clean-up",
    parts: ["LOW CUT", "NOISE", "CLICKS", "POPS", "SIBILANCE", "BREATHS", "GAPS"],
    part_tips: [
        "Cuts what lies under the chosen frequency, at 12 dB per octave: rumble, knocks on the microphone stand.",
        "The background noise: hiss, fans, hum. Its spectrum is learned between the notes. A band at the level of the noise is turned down; a band that stands clear of it is not touched at all.",
        "Mouth clicks: tongue and lip smacks, a few thousandths of a second. They are found because a voice cannot make them, and drawn again from what surrounds them.",
        "Pops: the blast of a \"p\" or a \"b\" hitting the capsule. Only the bottom of the spectrum is turned down, for as long as the blow lasts.",
        "Sibilants: \"s\", \"sh\", \"z\". Only the top of the spectrum is turned down, and the more so as the sibilant is loud against the voice.",
        "The breaths between phrases: turned down, not cut. A breathy consonant right against a note is not one.",
        "What is left between the phrases, away from any note. Breaths are not part of it: they have their own control.",
    ],
    knobs: ["Frequency", "Reduction", "Sensitivity", "Reduction", "Reduction", "Reduction", "Reduction"],
    knob_tips: [
        "Frequency under which the sound is cut.",
        "By how much the noise is turned down, at most. 12 dB is plainly heard without artefacts; beyond, listen to what is taken off.",
        "How readily a spike is taken for a click. Too high, and the attacks of consonants get softened.",
        "By how much the bottom of a pop is turned down, at most.",
        "By how much the top of a sibilant is turned down, at most.",
        "By how much a breath is turned down.",
        "By how much the gaps are turned down.",
    ],
    on_tip: "Click to switch on or off.",
    found: "×{count}",
    zoom_tip: "Length shown.",
    freeze: "Freeze",
    freeze_tip: "Stops the scrolling for a closer look. The sound goes on.",
    delta: "Hear what is removed",
    delta_tip: "Plays what is taken off instead of what is left: if the voice can be recognised in it, it is too much.",
    bypass: "Bypass",
    bypass_tip: "Lets the sound through without cleaning it, with the same delay, to compare.",
    centre: "Centre",
    centre_tip: "When only one of the two channels carries the take and the other is empty (a microphone recorded on one input of a stereo pair), it is played on both, at the same level. A take that is on both sides is left alone.",
    centred: ["Take on the left only: played on both sides", "Take on the right only: played on both sides"],
    language_tip: "Interface language",
    listening_to_delta: "Playing what is taken off",
    bypassed: "Bypassed",
    no_sound: "Waiting for sound",
    scope_tip: "Bright, what comes out. Above it, in colour, what was taken off: each colour is that of one of the parts below. The marks at the top show what was recognised.",
    hints: "Drag to set · Shift for fine steps · double-click for the default · wheel",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locale_gives_its_language() {
        assert_eq!(Lang::from_locale("fr_FR.UTF-8"), Some(Lang::Fr));
        assert_eq!(Lang::from_locale("en-GB"), Some(Lang::En));
        assert_eq!(Lang::from_locale("de_DE"), None);
        assert_eq!(Lang::Fr.next(), Lang::En);
    }

    #[test]
    fn no_text_is_missing_in_either_language() {
        for lang in Lang::ALL {
            let text = lang.strings();
            let all = text
                .parts
                .iter()
                .chain(&text.part_tips)
                .chain(&text.knobs)
                .chain(&text.knob_tips);
            assert!(all.into_iter().all(|s| !s.is_empty()));
            assert!(text.found.contains("{count}"));
        }
    }
}

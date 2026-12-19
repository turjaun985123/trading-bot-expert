//! Theme colour palette constants and WCAG contrast pairs for the GUI.
//!
//! This module is fully self-contained (std only) so the GUI crate can use
//! it before any rendering backend is chosen. Colours are plain 8-bit RGB
//! triples; contrast helpers implement the WCAG 2.x relative-luminance and
//! contrast-ratio formulas so text/background combinations can be checked
//! for readability (AA / AAA) without pulling in a graphics dependency.
//!
//! Two built-in palettes are provided: [`Palette::DARK`] (the default for a
//! trading dashboard) and [`Palette::LIGHT`]. Their principal text pairs
//! are exposed as [`ContrastPair`] constants and are verified by tests to
//! meet at least WCAG AA for normal text.

/// An 8-bit-per-channel RGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red channel, `0..=255`.
    pub r: u8,
    /// Green channel, `0..=255`.
    pub g: u8,
    /// Blue channel, `0..=255`.
    pub b: u8,
}

impl Rgb {
    /// Pure black.
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);
    /// Pure white.
    pub const WHITE: Rgb = Rgb::new(255, 255, 255);

    /// Creates a colour from its channels.
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    /// Creates a colour from a packed `0xRRGGBB` value.
    pub const fn from_packed(value: u32) -> Rgb {
        let r = ((value >> 16) & 0xFF) as u8;
        let g = ((value >> 8) & 0xFF) as u8;
        let b = (value & 0xFF) as u8;
        Rgb::new(r, g, b)
    }

    /// Returns the packed `0xRRGGBB` representation.
    pub const fn to_packed(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    /// Parses `#RRGGBB` or `RRGGBB` (case-insensitive).
    ///
    /// Returns `None` for empty, short, over-long, non-ASCII, or non-hex
    /// input instead of panicking.
    pub fn from_hex(text: &str) -> Option<Rgb> {
        let digits = text.trim().strip_prefix('#').unwrap_or(text.trim());
        if digits.len() != 6 || !digits.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(&digits[0..2], 16).ok()?;
        let g = u8::from_str_radix(&digits[2..4], 16).ok()?;
        let b = u8::from_str_radix(&digits[4..6], 16).ok()?;
        Some(Rgb::new(r, g, b))
    }

    /// Formats the colour as `#RRGGBB` with uppercase hex digits.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// WCAG 2.x relative luminance in `0.0..=1.0` (black is 0, white is 1).
    pub fn relative_luminance(self) -> f64 {
        fn linearize(channel: u8) -> f64 {
            let c = f64::from(channel) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linearize(self.r) + 0.7152 * linearize(self.g) + 0.0722 * linearize(self.b)
    }

    /// WCAG contrast ratio against `other`, in `1.0..=21.0`.
    ///
    /// The ratio is symmetric: argument order does not matter.
    pub fn contrast_ratio(self, other: Rgb) -> f64 {
        contrast_ratio(self, other)
    }

    /// Whether the colour is perceptually dark (luminance below the
    /// midpoint of the WCAG scale's useful range).
    pub fn is_dark(self) -> bool {
        self.relative_luminance() < 0.179
    }

    /// Linearly blends toward `other`; `factor` is clamped to `0.0..=1.0`.
    ///
    /// A factor of `0.0` returns `self`, `1.0` returns `other`, and a
    /// non-finite factor is treated as `0.0`.
    pub fn blend(self, other: Rgb, factor: f64) -> Rgb {
        let t = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            0.0
        };
        fn mix(a: u8, b: u8, t: f64) -> u8 {
            let value = f64::from(a) + (f64::from(b) - f64::from(a)) * t;
            value.round().clamp(0.0, 255.0) as u8
        }
        Rgb::new(
            mix(self.r, other.r, t),
            mix(self.g, other.g, t),
            mix(self.b, other.b, t),
        )
    }

    /// Returns black or white, whichever contrasts better on this colour
    /// when used as a background.
    pub fn best_text_on(self) -> Rgb {
        if self.contrast_ratio(Rgb::WHITE) >= self.contrast_ratio(Rgb::BLACK) {
            Rgb::WHITE
        } else {
            Rgb::BLACK
        }
    }
}

/// WCAG contrast ratio between two colours, in `1.0..=21.0`.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let la = a.relative_luminance();
    let lb = b.relative_luminance();
    let (lighter, darker) = if la >= lb { (la, lb) } else { (lb, la) };
    (lighter + 0.05) / (darker + 0.05)
}

/// A foreground/background combination with a human-readable label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContrastPair {
    /// Short label, e.g. `"body text on background"`.
    pub label: &'static str,
    /// Foreground (text or icon) colour.
    pub foreground: Rgb,
    /// Background colour behind the foreground.
    pub background: Rgb,
}

impl ContrastPair {
    /// Creates a labelled contrast pair.
    pub const fn new(label: &'static str, foreground: Rgb, background: Rgb) -> ContrastPair {
        ContrastPair {
            label,
            foreground,
            background,
        }
    }

    /// The pair's WCAG contrast ratio, in `1.0..=21.0`.
    pub fn ratio(self) -> f64 {
        contrast_ratio(self.foreground, self.background)
    }

    /// Whether the pair meets WCAG AA for normal text (ratio >= 4.5).
    pub fn passes_aa(self) -> bool {
        self.ratio() >= 4.5
    }

    /// Whether the pair meets WCAG AA for large text (ratio >= 3.0).
    pub fn passes_aa_large(self) -> bool {
        self.ratio() >= 3.0
    }

    /// Whether the pair meets WCAG AAA for normal text (ratio >= 7.0).
    pub fn passes_aaa(self) -> bool {
        self.ratio() >= 7.0
    }
}

/// A complete GUI colour palette.
///
/// Semantic names (rather than raw hues) keep call sites stable when the
/// palette is retuned. `positive` / `negative` are for signed values such
/// as price movement direction only; they carry no claim about outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Window background.
    pub background: Rgb,
    /// Raised panel / card surface.
    pub surface: Rgb,
    /// Primary body text.
    pub text: Rgb,
    /// Secondary / muted text.
    pub text_muted: Rgb,
    /// Accent for primary actions and selection.
    pub accent: Rgb,
    /// Text drawn on top of `accent`.
    pub on_accent: Rgb,
    /// Positive-direction indicator (e.g. an up tick).
    pub positive: Rgb,
    /// Negative-direction indicator (e.g. a down tick).
    pub negative: Rgb,
    /// Warning indicator.
    pub warning: Rgb,
    /// Borders and dividers.
    pub border: Rgb,
}

impl Palette {
    /// Default dark palette for the trading dashboard.
    pub const DARK: Palette = Palette {
        background: Rgb::new(0x12, 0x14, 0x18),
        surface: Rgb::new(0x1C, 0x20, 0x27),
        text: Rgb::new(0xE8, 0xEA, 0xED),
        text_muted: Rgb::new(0xB0, 0xB7, 0xC3),
        accent: Rgb::new(0x4C, 0x8D, 0xFF),
        on_accent: Rgb::new(0x0B, 0x12, 0x20),
        positive: Rgb::new(0x3F, 0xC9, 0x7A),
        negative: Rgb::new(0xFF, 0x7A, 0x72),
        warning: Rgb::new(0xFF, 0xC4, 0x4D),
        border: Rgb::new(0x33, 0x3A, 0x45),
    };

    /// Light palette for bright environments.
    pub const LIGHT: Palette = Palette {
        background: Rgb::new(0xFF, 0xFF, 0xFF),
        surface: Rgb::new(0xF2, 0xF4, 0xF7),
        text: Rgb::new(0x1A, 0x1D, 0x23),
        text_muted: Rgb::new(0x4A, 0x52, 0x5E),
        accent: Rgb::new(0x1D, 0x5F, 0xD6),
        on_accent: Rgb::new(0xFF, 0xFF, 0xFF),
        positive: Rgb::new(0x0E, 0x7A, 0x3E),
        negative: Rgb::new(0xC0, 0x27, 0x1B),
        warning: Rgb::new(0x8A, 0x5A, 0x00),
        border: Rgb::new(0xD0, 0xD7, 0xE3),
    };

    /// The principal text contrast pairs of this palette.
    ///
    /// Every returned pair is expected to pass WCAG AA for normal text;
    /// the built-in palettes are held to that by tests.
    pub const fn text_pairs(self) -> [ContrastPair; 5] {
        [
            ContrastPair::new("text on background", self.text, self.background),
            ContrastPair::new("text on surface", self.text, self.surface),
            ContrastPair::new("muted text on background", self.text_muted, self.background),
            ContrastPair::new("muted text on surface", self.text_muted, self.surface),
            ContrastPair::new("on-accent text on accent", self.on_accent, self.accent),
        ]
    }

    /// Indicator pairs (positive / negative / warning on background).
    ///
    /// These are held to WCAG AA for large text / graphical objects
    /// (ratio >= 3.0) rather than normal-text AA.
    pub const fn indicator_pairs(self) -> [ContrastPair; 3] {
        [
            ContrastPair::new("positive on background", self.positive, self.background),
            ContrastPair::new("negative on background", self.negative, self.background),
            ContrastPair::new("warning on background", self.warning, self.background),
        ]
    }

    /// Whether every principal text pair passes WCAG AA for normal text.
    pub fn passes_aa(self) -> bool {
        self.text_pairs().iter().all(|pair| pair.passes_aa())
    }
}

/// Principal text pairs of the dark palette.
pub const DARK_TEXT_PAIRS: [ContrastPair; 5] = Palette::DARK.text_pairs();

/// Principal text pairs of the light palette.
pub const LIGHT_TEXT_PAIRS: [ContrastPair; 5] = Palette::LIGHT.text_pairs();

/// Indicator pairs of the dark palette.
pub const DARK_INDICATOR_PAIRS: [ContrastPair; 3] = Palette::DARK.indicator_pairs();

/// Indicator pairs of the light palette.
pub const LIGHT_INDICATOR_PAIRS: [ContrastPair; 3] = Palette::LIGHT.indicator_pairs();

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64, epsilon: f64) -> bool {
        (actual - expected).abs() < epsilon
    }

    #[test]
    fn black_on_white_is_maximum_contrast() {
        let ratio = contrast_ratio(Rgb::BLACK, Rgb::WHITE);
        assert!(approx(ratio, 21.0, 0.01), "ratio was {ratio}");
        // Symmetric, and identical colours give the minimum ratio.
        assert!(approx(contrast_ratio(Rgb::WHITE, Rgb::BLACK), ratio, 1e-9));
        assert!(approx(contrast_ratio(Rgb::WHITE, Rgb::WHITE), 1.0, 1e-9));
        assert!(approx(Rgb::BLACK.relative_luminance(), 0.0, 1e-9));
        assert!(approx(Rgb::WHITE.relative_luminance(), 1.0, 1e-9));
    }

    #[test]
    fn hex_and_packed_round_trip_and_reject_bad_input() {
        let colour = Rgb::new(0x4C, 0x8D, 0xFF);
        assert_eq!(colour.to_hex(), "#4C8DFF");
        assert_eq!(Rgb::from_hex("#4c8dff"), Some(colour));
        assert_eq!(Rgb::from_hex("4C8DFF"), Some(colour));
        assert_eq!(Rgb::from_packed(0x4C_8D_FF), colour);
        assert_eq!(colour.to_packed(), 0x4C_8D_FF);
        for bad in ["", "#", "#12345", "#1234567", "#GGGGGG", "zzzzzz"] {
            assert_eq!(Rgb::from_hex(bad), None, "input {bad:?}");
        }
    }

    #[test]
    fn built_in_palettes_pass_aa_text_contrast() {
        for palette in [Palette::DARK, Palette::LIGHT] {
            assert!(palette.passes_aa());
            for pair in palette.text_pairs() {
                assert!(
                    pair.passes_aa(),
                    "{} ratio {:.2} below AA",
                    pair.label,
                    pair.ratio()
                );
            }
            for pair in palette.indicator_pairs() {
                assert!(
                    pair.passes_aa_large(),
                    "{} ratio {:.2} below AA large",
                    pair.label,
                    pair.ratio()
                );
            }
        }
        assert_eq!(DARK_TEXT_PAIRS.len(), 5);
        assert_eq!(LIGHT_TEXT_PAIRS.len(), 5);
        assert!(DARK_INDICATOR_PAIRS.iter().all(|p| p.passes_aa_large()));
        assert!(LIGHT_INDICATOR_PAIRS.iter().all(|p| p.passes_aa_large()));
    }

    #[test]
    fn blend_and_best_text_behave_at_edges() {
        assert_eq!(Rgb::BLACK.blend(Rgb::WHITE, 0.0), Rgb::BLACK);
        assert_eq!(Rgb::BLACK.blend(Rgb::WHITE, 1.0), Rgb::WHITE);
        assert_eq!(Rgb::BLACK.blend(Rgb::WHITE, 0.5), Rgb::new(128, 128, 128));
        // Out-of-range and non-finite factors are clamped, never panic.
        assert_eq!(Rgb::BLACK.blend(Rgb::WHITE, 2.0), Rgb::WHITE);
        assert_eq!(Rgb::BLACK.blend(Rgb::WHITE, f64::NAN), Rgb::BLACK);
        assert_eq!(Palette::DARK.background.best_text_on(), Rgb::WHITE);
        assert_eq!(Palette::LIGHT.background.best_text_on(), Rgb::BLACK);
        assert!(Palette::DARK.background.is_dark());
        assert!(!Palette::LIGHT.background.is_dark());
    }
}

//! Emoji sequence rules: which characters combine into one image and which show as emoji by
//! default. Text layout uses them for columns and wrapping, the renderer to compose sequences.
//!
//! Compact range tables embedded here are derived from Unicode UTS #51 (Unicode 18.0.0,
//! `Unicode-3.0` license).

use crate::text::unicode::{in_packed_ranges, pack_range};

/// Variation selector 15: requests text presentation.
pub const VS15: char = '\u{fe0e}';
/// Variation selector 16: requests emoji presentation.
pub const VS16: char = '\u{fe0f}';
/// Zero-width joiner: joins the emoji before and after it into one image.
pub const ZWJ: char = '\u{200d}';
/// Keycap: combines with a preceding digit, `#` or `*` into a key image.
pub const KEYCAP: char = '\u{20e3}';

/// Unicode 18.0.0 `Emoji_Presentation` — 80 sorted disjoint ranges covering 1,228 code points.
const EMOJI_PRESENTATION_RANGES: &[u32] = &[
    pack_range(0x231A, 0x231B),
    pack_range(0x23E9, 0x23EC),
    pack_range(0x23F0, 0x23F0),
    pack_range(0x23F3, 0x23F3),
    pack_range(0x25FD, 0x25FE),
    pack_range(0x2614, 0x2615),
    pack_range(0x2648, 0x2653),
    pack_range(0x267F, 0x267F),
    pack_range(0x2693, 0x2693),
    pack_range(0x26A1, 0x26A1),
    pack_range(0x26AA, 0x26AB),
    pack_range(0x26BD, 0x26BE),
    pack_range(0x26C4, 0x26C5),
    pack_range(0x26CE, 0x26CE),
    pack_range(0x26D4, 0x26D4),
    pack_range(0x26EA, 0x26EA),
    pack_range(0x26F2, 0x26F3),
    pack_range(0x26F5, 0x26F5),
    pack_range(0x26FA, 0x26FA),
    pack_range(0x26FD, 0x26FD),
    pack_range(0x2705, 0x2705),
    pack_range(0x270A, 0x270B),
    pack_range(0x2728, 0x2728),
    pack_range(0x274C, 0x274C),
    pack_range(0x274E, 0x274E),
    pack_range(0x2753, 0x2755),
    pack_range(0x2757, 0x2757),
    pack_range(0x2795, 0x2797),
    pack_range(0x27B0, 0x27B0),
    pack_range(0x27BF, 0x27BF),
    pack_range(0x2B1B, 0x2B1C),
    pack_range(0x2B50, 0x2B50),
    pack_range(0x2B55, 0x2B55),
    pack_range(0x1F004, 0x1F004),
    pack_range(0x1F0CF, 0x1F0CF),
    pack_range(0x1F18E, 0x1F18E),
    pack_range(0x1F191, 0x1F19A),
    pack_range(0x1F1E6, 0x1F1FF),
    pack_range(0x1F201, 0x1F201),
    pack_range(0x1F21A, 0x1F21A),
    pack_range(0x1F22F, 0x1F22F),
    pack_range(0x1F232, 0x1F236),
    pack_range(0x1F238, 0x1F23A),
    pack_range(0x1F250, 0x1F251),
    pack_range(0x1F300, 0x1F320),
    pack_range(0x1F32D, 0x1F335),
    pack_range(0x1F337, 0x1F37C),
    pack_range(0x1F37E, 0x1F393),
    pack_range(0x1F3A0, 0x1F3CA),
    pack_range(0x1F3CF, 0x1F3D3),
    pack_range(0x1F3E0, 0x1F3F0),
    pack_range(0x1F3F4, 0x1F3F4),
    pack_range(0x1F3F8, 0x1F43E),
    pack_range(0x1F440, 0x1F440),
    pack_range(0x1F442, 0x1F4FC),
    pack_range(0x1F4FF, 0x1F53D),
    pack_range(0x1F54B, 0x1F54E),
    pack_range(0x1F550, 0x1F567),
    pack_range(0x1F57A, 0x1F57A),
    pack_range(0x1F595, 0x1F596),
    pack_range(0x1F5A4, 0x1F5A4),
    pack_range(0x1F5FB, 0x1F64F),
    pack_range(0x1F680, 0x1F6C5),
    pack_range(0x1F6CC, 0x1F6CC),
    pack_range(0x1F6D0, 0x1F6D2),
    pack_range(0x1F6D5, 0x1F6D9),
    pack_range(0x1F6DC, 0x1F6DF),
    pack_range(0x1F6EB, 0x1F6EC),
    pack_range(0x1F6F4, 0x1F6FC),
    pack_range(0x1F7E0, 0x1F7EB),
    pack_range(0x1F7F0, 0x1F7F0),
    pack_range(0x1F90C, 0x1F93A),
    pack_range(0x1F93C, 0x1F945),
    pack_range(0x1F947, 0x1F9FF),
    pack_range(0x1FA70, 0x1FA7C),
    pack_range(0x1FA80, 0x1FAC6),
    pack_range(0x1FAC8, 0x1FAC8),
    pack_range(0x1FACC, 0x1FADD),
    pack_range(0x1FADF, 0x1FAEB),
    pack_range(0x1FAEF, 0x1FAFA),
];

/// Unicode 18.0.0 non-ASCII `Emoji=Yes` — 147 sorted disjoint ranges covering 1,435 code points.
const EMOJI_NON_ASCII_RANGES: &[u32] = &[
    pack_range(0x00A9, 0x00A9),
    pack_range(0x00AE, 0x00AE),
    pack_range(0x203C, 0x203C),
    pack_range(0x2049, 0x2049),
    pack_range(0x2122, 0x2122),
    pack_range(0x2139, 0x2139),
    pack_range(0x2194, 0x2199),
    pack_range(0x21A9, 0x21AA),
    pack_range(0x231A, 0x231B),
    pack_range(0x2328, 0x2328),
    pack_range(0x23CF, 0x23CF),
    pack_range(0x23E9, 0x23F3),
    pack_range(0x23F8, 0x23FA),
    pack_range(0x24C2, 0x24C2),
    pack_range(0x25AA, 0x25AB),
    pack_range(0x25B6, 0x25B6),
    pack_range(0x25C0, 0x25C0),
    pack_range(0x25FB, 0x25FE),
    pack_range(0x2600, 0x2604),
    pack_range(0x260E, 0x260E),
    pack_range(0x2611, 0x2611),
    pack_range(0x2614, 0x2615),
    pack_range(0x2618, 0x2618),
    pack_range(0x261D, 0x261D),
    pack_range(0x2620, 0x2620),
    pack_range(0x2622, 0x2623),
    pack_range(0x2626, 0x2626),
    pack_range(0x262A, 0x262A),
    pack_range(0x262E, 0x262F),
    pack_range(0x2638, 0x263A),
    pack_range(0x2640, 0x2640),
    pack_range(0x2642, 0x2642),
    pack_range(0x2648, 0x2653),
    pack_range(0x265F, 0x2660),
    pack_range(0x2663, 0x2663),
    pack_range(0x2665, 0x2666),
    pack_range(0x2668, 0x2668),
    pack_range(0x267B, 0x267B),
    pack_range(0x267E, 0x267F),
    pack_range(0x2692, 0x2697),
    pack_range(0x2699, 0x2699),
    pack_range(0x269B, 0x269C),
    pack_range(0x26A0, 0x26A1),
    pack_range(0x26A7, 0x26A7),
    pack_range(0x26AA, 0x26AB),
    pack_range(0x26B0, 0x26B1),
    pack_range(0x26BD, 0x26BE),
    pack_range(0x26C4, 0x26C5),
    pack_range(0x26C8, 0x26C8),
    pack_range(0x26CE, 0x26CF),
    pack_range(0x26D1, 0x26D1),
    pack_range(0x26D3, 0x26D4),
    pack_range(0x26E9, 0x26EA),
    pack_range(0x26F0, 0x26F5),
    pack_range(0x26F7, 0x26FA),
    pack_range(0x26FD, 0x26FD),
    pack_range(0x2702, 0x2702),
    pack_range(0x2705, 0x2705),
    pack_range(0x2708, 0x270D),
    pack_range(0x270F, 0x270F),
    pack_range(0x2712, 0x2712),
    pack_range(0x2714, 0x2714),
    pack_range(0x2716, 0x2716),
    pack_range(0x271D, 0x271D),
    pack_range(0x2721, 0x2721),
    pack_range(0x2728, 0x2728),
    pack_range(0x2733, 0x2734),
    pack_range(0x2744, 0x2744),
    pack_range(0x2747, 0x2747),
    pack_range(0x274C, 0x274C),
    pack_range(0x274E, 0x274E),
    pack_range(0x2753, 0x2755),
    pack_range(0x2757, 0x2757),
    pack_range(0x2763, 0x2764),
    pack_range(0x2795, 0x2797),
    pack_range(0x27A1, 0x27A1),
    pack_range(0x27B0, 0x27B0),
    pack_range(0x27BF, 0x27BF),
    pack_range(0x2934, 0x2935),
    pack_range(0x2B05, 0x2B07),
    pack_range(0x2B1B, 0x2B1C),
    pack_range(0x2B50, 0x2B50),
    pack_range(0x2B55, 0x2B55),
    pack_range(0x3030, 0x3030),
    pack_range(0x303D, 0x303D),
    pack_range(0x3297, 0x3297),
    pack_range(0x3299, 0x3299),
    pack_range(0x1F004, 0x1F004),
    pack_range(0x1F0CF, 0x1F0CF),
    pack_range(0x1F170, 0x1F171),
    pack_range(0x1F17E, 0x1F17F),
    pack_range(0x1F18E, 0x1F18E),
    pack_range(0x1F191, 0x1F19A),
    pack_range(0x1F1E6, 0x1F1FF),
    pack_range(0x1F201, 0x1F202),
    pack_range(0x1F21A, 0x1F21A),
    pack_range(0x1F22F, 0x1F22F),
    pack_range(0x1F232, 0x1F23A),
    pack_range(0x1F250, 0x1F251),
    pack_range(0x1F300, 0x1F321),
    pack_range(0x1F324, 0x1F393),
    pack_range(0x1F396, 0x1F397),
    pack_range(0x1F399, 0x1F39B),
    pack_range(0x1F39E, 0x1F3F0),
    pack_range(0x1F3F3, 0x1F3F5),
    pack_range(0x1F3F7, 0x1F4FD),
    pack_range(0x1F4FF, 0x1F53D),
    pack_range(0x1F549, 0x1F54E),
    pack_range(0x1F550, 0x1F567),
    pack_range(0x1F56F, 0x1F570),
    pack_range(0x1F573, 0x1F57A),
    pack_range(0x1F587, 0x1F587),
    pack_range(0x1F58A, 0x1F58D),
    pack_range(0x1F590, 0x1F590),
    pack_range(0x1F595, 0x1F596),
    pack_range(0x1F5A4, 0x1F5A5),
    pack_range(0x1F5A8, 0x1F5A8),
    pack_range(0x1F5B1, 0x1F5B2),
    pack_range(0x1F5BC, 0x1F5BC),
    pack_range(0x1F5C2, 0x1F5C4),
    pack_range(0x1F5D1, 0x1F5D3),
    pack_range(0x1F5DC, 0x1F5DE),
    pack_range(0x1F5E1, 0x1F5E1),
    pack_range(0x1F5E3, 0x1F5E3),
    pack_range(0x1F5E8, 0x1F5E8),
    pack_range(0x1F5EF, 0x1F5EF),
    pack_range(0x1F5F3, 0x1F5F3),
    pack_range(0x1F5FA, 0x1F64F),
    pack_range(0x1F680, 0x1F6C5),
    pack_range(0x1F6CB, 0x1F6D2),
    pack_range(0x1F6D5, 0x1F6D9),
    pack_range(0x1F6DC, 0x1F6E5),
    pack_range(0x1F6E9, 0x1F6E9),
    pack_range(0x1F6EB, 0x1F6EC),
    pack_range(0x1F6F0, 0x1F6F0),
    pack_range(0x1F6F3, 0x1F6FC),
    pack_range(0x1F7E0, 0x1F7EB),
    pack_range(0x1F7F0, 0x1F7F0),
    pack_range(0x1F90C, 0x1F93A),
    pack_range(0x1F93C, 0x1F945),
    pack_range(0x1F947, 0x1F9FF),
    pack_range(0x1FA70, 0x1FA7C),
    pack_range(0x1FA80, 0x1FAC6),
    pack_range(0x1FAC8, 0x1FAC8),
    pack_range(0x1FACC, 0x1FADD),
    pack_range(0x1FADF, 0x1FAEB),
    pack_range(0x1FAEF, 0x1FAFA),
];

/// Unicode 18.0.0 `Emoji_Modifier_Base` — 40 sorted disjoint ranges covering 136 code points.
const EMOJI_MODIFIER_BASE_RANGES: &[u32] = &[
    pack_range(0x261D, 0x261D),
    pack_range(0x26F9, 0x26F9),
    pack_range(0x270A, 0x270D),
    pack_range(0x1F385, 0x1F385),
    pack_range(0x1F3C2, 0x1F3C4),
    pack_range(0x1F3C7, 0x1F3C7),
    pack_range(0x1F3CA, 0x1F3CC),
    pack_range(0x1F442, 0x1F443),
    pack_range(0x1F446, 0x1F450),
    pack_range(0x1F466, 0x1F478),
    pack_range(0x1F47C, 0x1F47C),
    pack_range(0x1F481, 0x1F483),
    pack_range(0x1F485, 0x1F487),
    pack_range(0x1F48F, 0x1F48F),
    pack_range(0x1F491, 0x1F491),
    pack_range(0x1F4AA, 0x1F4AA),
    pack_range(0x1F574, 0x1F575),
    pack_range(0x1F57A, 0x1F57A),
    pack_range(0x1F590, 0x1F590),
    pack_range(0x1F595, 0x1F596),
    pack_range(0x1F645, 0x1F647),
    pack_range(0x1F64B, 0x1F64F),
    pack_range(0x1F6A3, 0x1F6A3),
    pack_range(0x1F6B4, 0x1F6B6),
    pack_range(0x1F6C0, 0x1F6C0),
    pack_range(0x1F6CC, 0x1F6CC),
    pack_range(0x1F90C, 0x1F90C),
    pack_range(0x1F90F, 0x1F90F),
    pack_range(0x1F918, 0x1F91F),
    pack_range(0x1F926, 0x1F926),
    pack_range(0x1F930, 0x1F939),
    pack_range(0x1F93C, 0x1F93E),
    pack_range(0x1F977, 0x1F977),
    pack_range(0x1F9B5, 0x1F9B6),
    pack_range(0x1F9B8, 0x1F9B9),
    pack_range(0x1F9BB, 0x1F9BB),
    pack_range(0x1F9CD, 0x1F9CF),
    pack_range(0x1F9D1, 0x1F9DD),
    pack_range(0x1FAC3, 0x1FAC5),
    pack_range(0x1FAF0, 0x1FAFA),
];

/// Returns whether `c` shows as emoji by default (not `☺` or `✔`): `Emoji_Presentation`.
pub fn presentation(c: char) -> bool {
    // The first such character is U+231A.
    c >= '\u{231a}' && in_packed_ranges(EMOJI_PRESENTATION_RANGES, c)
}

/// Returns whether `c` is a skin tone modifier (U+1F3FB to U+1F3FF).
pub fn modifier(c: char) -> bool {
    matches!(c, '\u{1f3fb}'..='\u{1f3ff}')
}

/// Returns whether `c` is a regional indicator (U+1F1E6 to U+1F1FF); two form a flag.
pub fn regional(c: char) -> bool {
    matches!(c, '\u{1f1e6}'..='\u{1f1ff}')
}

/// Tag characters, which spell regional flags.
fn tag(c: char) -> bool {
    matches!(c, '\u{e0020}'..='\u{e007f}')
}

fn keycap_base(c: char) -> bool {
    matches!(c, '0'..='9' | '#' | '*')
}

/// Returns whether `c` is an emoji other than a digit, `#` or `*`: it may follow a joiner.
fn emoji(c: char) -> bool {
    !c.is_ascii() && in_packed_ranges(EMOJI_NON_ASCII_RANGES, c)
}

/// Returns whether a skin tone may follow `c`.
fn modifier_base(c: char) -> bool {
    c >= '\u{261d}' && in_packed_ranges(EMOJI_MODIFIER_BASE_RANGES, c)
}

/// Whether a zero-width joiner may follow `c`.
fn ends_emoji(c: char) -> bool {
    presentation(c) || c == VS16 || modifier(c) || c == '\u{e007f}'
}

/// Returns whether `c` continues the emoji sequence after the two characters `before` it (farther
/// first, `None` when absent).
///
/// - A variation selector follows any visible character.
/// - A skin tone follows an emoji that takes one, or VS16.
/// - A keycap follows a digit, `#` or `*`, optionally with VS16 between.
/// - A tag character follows U+1F3F4 or another tag character.
/// - A zero-width joiner follows an emoji, and joins an emoji after it. Joiners in Indic scripts do
///   not count.
///
/// For regional indicator pairs see [`sequence_len`].
pub fn joined(before: (Option<char>, Option<char>), c: char) -> bool {
    let (Some(previous), earlier) = (before.1, before.0) else {
        return false;
    };
    // Everything that continues a sequence is at least ZWJ.
    if c < ZWJ {
        return false;
    }
    match c {
        VS15 | VS16 => !(previous.is_whitespace() || previous.is_control() || previous == ZWJ),
        ZWJ => ends_emoji(previous),
        KEYCAP => keycap_base(previous) || (previous == VS16 && earlier.is_some_and(keycap_base)),
        c if modifier(c) => modifier_base(previous) || previous == VS16,
        c if tag(c) => tag(previous) || previous == '\u{1f3f4}',
        c => previous == ZWJ && emoji(c) && earlier.is_some_and(ends_emoji),
    }
}

/// Returns the length in characters of the emoji sequence at the start of `chars`: 1 without a
/// multi-character sequence, 0 when empty.
pub fn sequence_len(chars: impl IntoIterator<Item = char>) -> usize {
    let mut chars = chars.into_iter();
    let Some(base) = chars.next() else {
        return 0;
    };
    if regional(base) {
        return 1 + usize::from(chars.next().is_some_and(regional));
    }
    let mut before = (None, Some(base));
    let mut len = 1;
    for c in chars {
        if !joined(before, c) {
            break;
        }
        before = (before.1, Some(c));
        len += 1;
    }
    len
}

/// Returns whether `c` right after `previous` may belong to the same emoji sequence.
///
/// A cheap filter: confirm a true result with [`sequence_len`] or [`joined`].
#[inline]
pub fn may_join(previous: char, c: char) -> bool {
    c >= ZWJ
        && (previous == ZWJ
            || matches!(c, VS15 | VS16 | ZWJ | KEYCAP)
            || modifier(c)
            || tag(c)
            || (regional(previous) && regional(c)))
}

/// Returns whether the sequence `unit` shows as emoji.
///
/// Sequences with VS15 show as text. ASCII is emoji only in a keycap.
pub fn presents_as_emoji(unit: &str) -> bool {
    let base = unit.chars().next().unwrap_or(' ');
    !unit.contains(VS15) && (!base.is_ascii() || unit.contains(KEYCAP))
}

/// Returns whether `c` is not drawn on its own within a sequence.
pub fn ignorable(c: char) -> bool {
    matches!(c, VS15 | VS16 | ZWJ) || tag(c)
}

/// One drawing unit of a text: a single character or an emoji sequence.
pub enum Unit<'a> {
    /// A single character.
    Char(char),
    /// An emoji sequence of several characters.
    Sequence(&'a str),
}

/// Splits `text` into drawing units.
pub fn units(text: &str) -> impl Iterator<Item = Unit<'_>> {
    indexed_units(text).map(|(_, unit)| unit)
}

/// Splits text into drawing units with their starting byte offsets.
pub(crate) fn indexed_units(text: &str) -> impl Iterator<Item = (usize, Unit<'_>)> {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, c) = chars.next()?;
        if !chars.peek().is_some_and(|&(_, next)| may_join(c, next)) {
            return Some((start, Unit::Char(c)));
        }
        let len = sequence_len(text[start..].chars());
        let mut end = start + c.len_utf8();
        for _ in 1..len {
            end += chars.next().map_or(0, |(_, c)| c.len_utf8());
        }
        let unit = match len {
            1 => Unit::Char(c),
            _ => Unit::Sequence(&text[start..end]),
        };
        Some((start, unit))
    })
}

#[cfg(test)]
mod tests;

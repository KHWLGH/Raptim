//! Where lines of a paragraph may break: a compact, zero-allocation UAX #14 / CJK-kinsoku +
//! ASCII/whitespace line breaker built on `unicode-segmentation` grapheme clusters.
//!
//! Keeps closing punctuation, small kana and the prolonged sound mark off the start of a line,
//! keeps opening punctuation off the end of a line, never splits grapheme clusters, never breaks
//! across no-break spaces or within formatted numbers, breaks after hyphens and zero-width
//! spaces, and breaks between CJK/emoji ideographs and beside Latin words.

use unicode_segmentation::{GraphemeIndices, UnicodeSegmentation};

/// The byte offsets in `paragraph` where a line may break, ascending, including its end and
/// possibly its start.
pub(super) fn breaks(paragraph: &str) -> Breaks<'_> {
    let mut graphemes = paragraph.grapheme_indices(true);
    let prev = graphemes
        .next()
        .map(|(at, g)| (at + g.len(), classify(g)));
    Breaks {
        len: paragraph.len(),
        graphemes,
        prev,
        done: paragraph.is_empty(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    /// Spaces and tabs (`' '`, `'\t'`). Never break before; allow break after.
    Space,
    /// Zero-width space (`U+200B`). Never break before; allow break after.
    Zwsp,
    /// Non-breaking joiners (NBSP, NNBSP, Word Joiner, ZWNBSP, non-breaking hyphen).
    /// Never break before or after.
    Glue,
    /// ASCII opening brackets (`(`, `[`, `{`). Never break after; do not break after Word.
    AsciiOpen,
    /// CJK / typographic opening brackets and quotes (`「`, `（`, `“`, ...). Never break after.
    CjkOpen,
    /// ASCII closing brackets and ending punctuation (`)`, `]`, `}`, `!`, `?`). Never break before.
    AsciiClose,
    /// CJK closing brackets, punctuation, small kana, iteration/prolonged marks.
    /// Never break before; allow break after.
    CjkClose,
    /// Numeric / word infix punctuation (`,`, `.`, `:`, `;`).
    /// Never break before; do not break before Word (keeps `1,000.5` intact).
    Infix,
    /// Hyphens and dashes (`-`, soft hyphen, en/em dash). Allow break after (not before digits/close).
    Hyphen,
    /// Slash (`/`). Allow break after (not before digits/close/slash).
    Slash,
    /// CJK ideographs, kana, Hangul, fullwidth forms, and pictographic emoji.
    /// Allow break before and after (subject to Open/Close/Glue/Space rules).
    Ideograph,
    /// Digits (`0..=9`). Behaves like Word, plus suppresses break after Hyphen/Slash (`-5`, `1/2`).
    Digit,
    /// Letters and all other non-ideograph characters (Latin, Cyrillic, Arabic, Hebrew, Thai, ...).
    Word,
}

fn classify(grapheme: &str) -> Class {
    let Some(c) = grapheme.chars().next() else {
        return Class::Word;
    };
    match c {
        ' ' | '\t' => Class::Space,
        '\u{200B}' => Class::Zwsp,
        '\u{00A0}' | '\u{202F}' | '\u{2060}' | '\u{FEFF}' | '\u{2011}' => Class::Glue,
        '(' | '[' | '{' => Class::AsciiOpen,
        '\u{00AB}'
        | '\u{2039}'
        | '\u{2018}'
        | '\u{201C}'
        | '\u{3008}'
        | '\u{300A}'
        | '\u{300C}'
        | '\u{300E}'
        | '\u{3010}'
        | '\u{3014}'
        | '\u{3016}'
        | '\u{3018}'
        | '\u{301A}'
        | '\u{301D}'
        | '\u{FF08}'
        | '\u{FF3B}'
        | '\u{FF5B}'
        | '\u{FF62}' => Class::CjkOpen,
        ')' | ']' | '}' | '!' | '?' | '%' | '\u{2030}' | '\u{00B0}' | '\u{2032}' | '\u{2033}'
        | '\u{00BB}' | '\u{203A}' | '\u{2019}' | '\u{201D}' => Class::AsciiClose,
        '\u{3001}'..='\u{3002}'
        | '\u{3005}'
        | '\u{3009}'
        | '\u{300B}'
        | '\u{300D}'
        | '\u{300F}'
        | '\u{3011}'
        | '\u{3015}'
        | '\u{3017}'
        | '\u{3019}'
        | '\u{301B}'
        | '\u{301C}'
        | '\u{301E}'..='\u{301F}'
        | '\u{3041}'
        | '\u{3043}'
        | '\u{3045}'
        | '\u{3047}'
        | '\u{3049}'
        | '\u{3063}'
        | '\u{3083}'
        | '\u{3085}'
        | '\u{3087}'
        | '\u{308E}'
        | '\u{3095}'..='\u{3096}'
        | '\u{309B}'..='\u{309E}'
        | '\u{30A1}'
        | '\u{30A3}'
        | '\u{30A5}'
        | '\u{30A7}'
        | '\u{30A9}'
        | '\u{30C3}'
        | '\u{30E3}'
        | '\u{30E5}'
        | '\u{30E7}'
        | '\u{30EE}'
        | '\u{30F5}'..='\u{30F6}'
        | '\u{30FB}'..='\u{30FC}'
        | '\u{30FD}'..='\u{30FE}'
        | '\u{FF01}'
        | '\u{FF09}'
        | '\u{FF0C}'..='\u{FF0E}'
        | '\u{FF1A}'..='\u{FF1B}'
        | '\u{FF1F}'
        | '\u{FF3D}'
        | '\u{FF5D}'
        | '\u{FF61}'
        | '\u{FF63}'..='\u{FF65}' => Class::CjkClose,
        ',' | '.' | ':' | ';' => Class::Infix,
        '-' | '\u{00AD}' | '\u{2010}' | '\u{2013}' | '\u{2014}' => Class::Hyphen,
        '/' => Class::Slash,
        '0'..='9' => Class::Digit,
        c if is_ideograph_or_emoji(c) => Class::Ideograph,
        _ => Class::Word,
    }
}

fn is_ideograph_or_emoji(c: char) -> bool {
    matches!(
        c as u32,
        // CJK radicals, symbols, punctuation (open/close already handled above), Hiragana, Katakana,
        // Bopomofo, Hangul compatibility, Kanbun, CJK strokes, Extension A, Unified Ideographs.
        0x2E80..=0x2FFF
            | 0x3000..=0x30FF
            | 0x3100..=0x31EF
            | 0x3200..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFF66..=0xFF9F
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x2FA1F
            // Dingbats, Misc Symbols, Emoji blocks.
            | 0x2600..=0x27BF
            | 0x1F000..=0x1FAFF
    )
}

/// Whether a line may break between a grapheme of class `prev` and one of class `next`.
fn can_break(prev: Class, next: Class) -> bool {
    // Never break before spaces, ZWSP, glue, or closing/infix punctuation.
    if matches!(
        next,
        Class::Space | Class::Zwsp | Class::Glue | Class::AsciiClose | Class::CjkClose | Class::Infix
    ) {
        return false;
    }
    // Never break after glue or opening punctuation.
    if matches!(prev, Class::Glue | Class::AsciiOpen | Class::CjkOpen) {
        return false;
    }
    // Always break after spaces or ZWSP (next is already known not to be Space/Zwsp/Glue/Close).
    if matches!(prev, Class::Space | Class::Zwsp) {
        return true;
    }
    match prev {
        Class::Hyphen => !matches!(next, Class::Digit | Class::Hyphen),
        Class::Slash => !matches!(next, Class::Digit | Class::Slash),
        Class::CjkClose => !matches!(next, Class::Hyphen | Class::Slash),
        Class::Ideograph => !matches!(next, Class::Hyphen),
        Class::Word | Class::Digit => matches!(next, Class::Ideograph | Class::CjkOpen),
        Class::AsciiClose => matches!(next, Class::Ideograph | Class::CjkOpen | Class::AsciiOpen),
        Class::Infix => matches!(next, Class::Ideograph | Class::CjkOpen),
        Class::Space | Class::Zwsp | Class::Glue | Class::AsciiOpen | Class::CjkOpen => false,
    }
}

pub(super) struct Breaks<'a> {
    len: usize,
    graphemes: GraphemeIndices<'a>,
    /// End byte offset and class of the previous grapheme cluster.
    prev: Option<(usize, Class)>,
    done: bool,
}

impl Iterator for Breaks<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        if self.done {
            return None;
        }
        for (at, g) in self.graphemes.by_ref() {
            let next_class = classify(g);
            let prev = self.prev.replace((at + g.len(), next_class));
            if let Some((prev_end, prev_class)) = prev
                && can_break(prev_class, next_class)
            {
                return Some(prev_end);
            }
        }
        self.done = true;
        Some(self.len)
    }
}

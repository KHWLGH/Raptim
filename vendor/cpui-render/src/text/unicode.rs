//! Unicode properties of characters, for choosing fonts and shaping.
//!
//! Compact range tables embedded here are derived from the Unicode Character Database
//! (Unicode 18.0.0, `Unicode-3.0` license).

use harfrust::Script;

/// Packs an inclusive Unicode scalar range `[start, end]` into a single `u32`
/// (`(start << 11) | (end - start)`), requiring `start <= 0x10_FFFF` (21 bits) and
/// `end - start <= 0x7FF` (11 bits).
pub(crate) const fn pack_range(start: u32, end: u32) -> u32 {
    debug_assert!(start <= end && start <= 0x10_FFFF && (end - start) <= 0x7FF);
    (start << 11) | (end - start)
}

/// Binary-searches a sorted, disjoint table of [`pack_range`] entries for `c`.
#[inline]
pub(crate) fn in_packed_ranges(ranges: &[u32], c: char) -> bool {
    let cp = c as u32;
    let i = ranges.partition_point(|&entry| (entry >> 11) <= cp);
    if i == 0 {
        return false;
    }
    let entry = ranges[i - 1];
    let start = entry >> 11;
    let end = start + (entry & 0x7FF);
    cp <= end
}

/// Unicode 18.0.0 General Category `Mn | Me | Mc | Cf` (NonspacingMark, EnclosingMark,
/// SpacingMark, Format) — 346 sorted disjoint ranges covering 2,750 code points.
const ATTACHES_RANGES: &[u32] = &[
    pack_range(0x00AD, 0x00AD),
    pack_range(0x0300, 0x036F),
    pack_range(0x0483, 0x0489),
    pack_range(0x0591, 0x05BD),
    pack_range(0x05BF, 0x05BF),
    pack_range(0x05C1, 0x05C2),
    pack_range(0x05C4, 0x05C5),
    pack_range(0x05C7, 0x05C9),
    pack_range(0x0600, 0x0605),
    pack_range(0x0610, 0x061A),
    pack_range(0x061C, 0x061C),
    pack_range(0x064B, 0x065F),
    pack_range(0x0670, 0x0670),
    pack_range(0x06D6, 0x06DD),
    pack_range(0x06DF, 0x06E4),
    pack_range(0x06E7, 0x06E8),
    pack_range(0x06EA, 0x06ED),
    pack_range(0x070F, 0x070F),
    pack_range(0x0711, 0x0711),
    pack_range(0x0730, 0x074A),
    pack_range(0x07A6, 0x07B0),
    pack_range(0x07EB, 0x07F3),
    pack_range(0x07FD, 0x07FD),
    pack_range(0x0816, 0x0819),
    pack_range(0x081B, 0x0823),
    pack_range(0x0825, 0x0827),
    pack_range(0x0829, 0x082D),
    pack_range(0x0859, 0x085B),
    pack_range(0x0890, 0x0891),
    pack_range(0x0897, 0x089F),
    pack_range(0x08CA, 0x0903),
    pack_range(0x093A, 0x093C),
    pack_range(0x093E, 0x094F),
    pack_range(0x0951, 0x0957),
    pack_range(0x0962, 0x0963),
    pack_range(0x0981, 0x0983),
    pack_range(0x09BC, 0x09BC),
    pack_range(0x09BE, 0x09C4),
    pack_range(0x09C7, 0x09C8),
    pack_range(0x09CB, 0x09CD),
    pack_range(0x09D7, 0x09D7),
    pack_range(0x09E2, 0x09E3),
    pack_range(0x09FE, 0x09FE),
    pack_range(0x0A01, 0x0A03),
    pack_range(0x0A3C, 0x0A3C),
    pack_range(0x0A3E, 0x0A42),
    pack_range(0x0A47, 0x0A48),
    pack_range(0x0A4B, 0x0A4D),
    pack_range(0x0A51, 0x0A51),
    pack_range(0x0A70, 0x0A71),
    pack_range(0x0A75, 0x0A75),
    pack_range(0x0A81, 0x0A83),
    pack_range(0x0ABC, 0x0ABC),
    pack_range(0x0ABE, 0x0AC5),
    pack_range(0x0AC7, 0x0AC9),
    pack_range(0x0ACB, 0x0ACD),
    pack_range(0x0AE2, 0x0AE3),
    pack_range(0x0AFA, 0x0AFF),
    pack_range(0x0B01, 0x0B03),
    pack_range(0x0B3C, 0x0B3C),
    pack_range(0x0B3E, 0x0B44),
    pack_range(0x0B47, 0x0B48),
    pack_range(0x0B4B, 0x0B4D),
    pack_range(0x0B53, 0x0B57),
    pack_range(0x0B62, 0x0B63),
    pack_range(0x0B82, 0x0B82),
    pack_range(0x0BBE, 0x0BC2),
    pack_range(0x0BC6, 0x0BC8),
    pack_range(0x0BCA, 0x0BCD),
    pack_range(0x0BD7, 0x0BD7),
    pack_range(0x0C00, 0x0C04),
    pack_range(0x0C3C, 0x0C3C),
    pack_range(0x0C3E, 0x0C44),
    pack_range(0x0C46, 0x0C48),
    pack_range(0x0C4A, 0x0C4D),
    pack_range(0x0C55, 0x0C56),
    pack_range(0x0C62, 0x0C63),
    pack_range(0x0C81, 0x0C83),
    pack_range(0x0CBC, 0x0CBC),
    pack_range(0x0CBE, 0x0CC4),
    pack_range(0x0CC6, 0x0CC8),
    pack_range(0x0CCA, 0x0CCD),
    pack_range(0x0CD5, 0x0CD6),
    pack_range(0x0CE2, 0x0CE3),
    pack_range(0x0CF3, 0x0CF3),
    pack_range(0x0D00, 0x0D03),
    pack_range(0x0D3B, 0x0D3C),
    pack_range(0x0D3E, 0x0D44),
    pack_range(0x0D46, 0x0D48),
    pack_range(0x0D4A, 0x0D4D),
    pack_range(0x0D57, 0x0D57),
    pack_range(0x0D62, 0x0D63),
    pack_range(0x0D81, 0x0D83),
    pack_range(0x0DCA, 0x0DCA),
    pack_range(0x0DCF, 0x0DD4),
    pack_range(0x0DD6, 0x0DD6),
    pack_range(0x0DD8, 0x0DDF),
    pack_range(0x0DF2, 0x0DF3),
    pack_range(0x0E31, 0x0E31),
    pack_range(0x0E34, 0x0E3A),
    pack_range(0x0E47, 0x0E4E),
    pack_range(0x0EB1, 0x0EB1),
    pack_range(0x0EB4, 0x0EBC),
    pack_range(0x0EC8, 0x0ECE),
    pack_range(0x0F18, 0x0F19),
    pack_range(0x0F35, 0x0F35),
    pack_range(0x0F37, 0x0F37),
    pack_range(0x0F39, 0x0F39),
    pack_range(0x0F3E, 0x0F3F),
    pack_range(0x0F71, 0x0F84),
    pack_range(0x0F86, 0x0F87),
    pack_range(0x0F8D, 0x0F97),
    pack_range(0x0F99, 0x0FBC),
    pack_range(0x0FC6, 0x0FC6),
    pack_range(0x102B, 0x103E),
    pack_range(0x1056, 0x1059),
    pack_range(0x105E, 0x1060),
    pack_range(0x1062, 0x1064),
    pack_range(0x1067, 0x106D),
    pack_range(0x1071, 0x1074),
    pack_range(0x1082, 0x108D),
    pack_range(0x108F, 0x108F),
    pack_range(0x109A, 0x109D),
    pack_range(0x135D, 0x135F),
    pack_range(0x1712, 0x1715),
    pack_range(0x1732, 0x1734),
    pack_range(0x1752, 0x1753),
    pack_range(0x1772, 0x1773),
    pack_range(0x17B4, 0x17D3),
    pack_range(0x17DD, 0x17DD),
    pack_range(0x180B, 0x180F),
    pack_range(0x1885, 0x1886),
    pack_range(0x18A9, 0x18A9),
    pack_range(0x1920, 0x192B),
    pack_range(0x1930, 0x193B),
    pack_range(0x1A17, 0x1A1B),
    pack_range(0x1A55, 0x1A5E),
    pack_range(0x1A60, 0x1A7C),
    pack_range(0x1A7F, 0x1A7F),
    pack_range(0x1AB0, 0x1AF0),
    pack_range(0x1B00, 0x1B04),
    pack_range(0x1B34, 0x1B44),
    pack_range(0x1B6B, 0x1B73),
    pack_range(0x1B80, 0x1B82),
    pack_range(0x1BA1, 0x1BAD),
    pack_range(0x1BE6, 0x1BF3),
    pack_range(0x1C24, 0x1C37),
    pack_range(0x1CD0, 0x1CD2),
    pack_range(0x1CD4, 0x1CE8),
    pack_range(0x1CED, 0x1CED),
    pack_range(0x1CF4, 0x1CF4),
    pack_range(0x1CF7, 0x1CF9),
    pack_range(0x1DC0, 0x1DFF),
    pack_range(0x200B, 0x200F),
    pack_range(0x202A, 0x202E),
    pack_range(0x2060, 0x2064),
    pack_range(0x2066, 0x206F),
    pack_range(0x20D0, 0x20F0),
    pack_range(0x2CEF, 0x2CF1),
    pack_range(0x2D7F, 0x2D7F),
    pack_range(0x2DE0, 0x2DFF),
    pack_range(0x302A, 0x302F),
    pack_range(0x3099, 0x309A),
    pack_range(0xA66F, 0xA672),
    pack_range(0xA674, 0xA67D),
    pack_range(0xA69E, 0xA69F),
    pack_range(0xA6F0, 0xA6F1),
    pack_range(0xA802, 0xA802),
    pack_range(0xA806, 0xA806),
    pack_range(0xA80B, 0xA80B),
    pack_range(0xA823, 0xA827),
    pack_range(0xA82C, 0xA82C),
    pack_range(0xA880, 0xA881),
    pack_range(0xA8B4, 0xA8C5),
    pack_range(0xA8E0, 0xA8F1),
    pack_range(0xA8FF, 0xA8FF),
    pack_range(0xA926, 0xA92D),
    pack_range(0xA947, 0xA953),
    pack_range(0xA980, 0xA983),
    pack_range(0xA9B3, 0xA9C0),
    pack_range(0xA9E5, 0xA9E5),
    pack_range(0xAA29, 0xAA36),
    pack_range(0xAA43, 0xAA43),
    pack_range(0xAA4C, 0xAA4D),
    pack_range(0xAA7B, 0xAA7D),
    pack_range(0xAAB0, 0xAAB0),
    pack_range(0xAAB2, 0xAAB4),
    pack_range(0xAAB7, 0xAAB8),
    pack_range(0xAABE, 0xAABF),
    pack_range(0xAAC1, 0xAAC1),
    pack_range(0xAAEB, 0xAAEF),
    pack_range(0xAAF5, 0xAAF6),
    pack_range(0xABE3, 0xABEA),
    pack_range(0xABEC, 0xABED),
    pack_range(0xFB1E, 0xFB1E),
    pack_range(0xFE00, 0xFE0F),
    pack_range(0xFE20, 0xFE2F),
    pack_range(0xFEFF, 0xFEFF),
    pack_range(0xFFF9, 0xFFFB),
    pack_range(0x101FD, 0x101FD),
    pack_range(0x102E0, 0x102E0),
    pack_range(0x10376, 0x1037A),
    pack_range(0x10A01, 0x10A03),
    pack_range(0x10A05, 0x10A06),
    pack_range(0x10A0C, 0x10A0F),
    pack_range(0x10A38, 0x10A3A),
    pack_range(0x10A3F, 0x10A3F),
    pack_range(0x10AE5, 0x10AE6),
    pack_range(0x10D24, 0x10D27),
    pack_range(0x10D69, 0x10D6D),
    pack_range(0x10EAB, 0x10EAC),
    pack_range(0x10ECB, 0x10ECF),
    pack_range(0x10EF0, 0x10EFF),
    pack_range(0x10F46, 0x10F50),
    pack_range(0x10F82, 0x10F85),
    pack_range(0x11000, 0x11002),
    pack_range(0x11038, 0x11046),
    pack_range(0x11070, 0x11070),
    pack_range(0x11073, 0x11074),
    pack_range(0x1107F, 0x11082),
    pack_range(0x110B0, 0x110BA),
    pack_range(0x110BD, 0x110BD),
    pack_range(0x110C2, 0x110C2),
    pack_range(0x110CD, 0x110CD),
    pack_range(0x11100, 0x11102),
    pack_range(0x11127, 0x11134),
    pack_range(0x11145, 0x11146),
    pack_range(0x11173, 0x11173),
    pack_range(0x11180, 0x11182),
    pack_range(0x111B3, 0x111C0),
    pack_range(0x111C9, 0x111CC),
    pack_range(0x111CE, 0x111CF),
    pack_range(0x1122C, 0x11237),
    pack_range(0x1123E, 0x1123E),
    pack_range(0x11241, 0x11241),
    pack_range(0x112DF, 0x112EA),
    pack_range(0x11300, 0x11303),
    pack_range(0x1133B, 0x1133C),
    pack_range(0x1133E, 0x11344),
    pack_range(0x11347, 0x11348),
    pack_range(0x1134B, 0x1134D),
    pack_range(0x11357, 0x11357),
    pack_range(0x11362, 0x11363),
    pack_range(0x11366, 0x1136C),
    pack_range(0x11370, 0x11374),
    pack_range(0x113B8, 0x113C0),
    pack_range(0x113C2, 0x113C2),
    pack_range(0x113C5, 0x113C5),
    pack_range(0x113C7, 0x113CA),
    pack_range(0x113CC, 0x113D0),
    pack_range(0x113D2, 0x113D2),
    pack_range(0x113E1, 0x113E2),
    pack_range(0x11435, 0x11446),
    pack_range(0x1145E, 0x1145E),
    pack_range(0x114B0, 0x114C3),
    pack_range(0x115AF, 0x115B5),
    pack_range(0x115B8, 0x115C0),
    pack_range(0x115DC, 0x115DD),
    pack_range(0x11630, 0x11640),
    pack_range(0x116AB, 0x116B7),
    pack_range(0x1171D, 0x1172B),
    pack_range(0x1182C, 0x1183A),
    pack_range(0x11930, 0x11935),
    pack_range(0x11937, 0x11938),
    pack_range(0x1193B, 0x1193E),
    pack_range(0x11940, 0x11940),
    pack_range(0x11942, 0x11943),
    pack_range(0x119D1, 0x119D7),
    pack_range(0x119DA, 0x119E0),
    pack_range(0x119E4, 0x119E4),
    pack_range(0x11A01, 0x11A0A),
    pack_range(0x11A33, 0x11A39),
    pack_range(0x11A3B, 0x11A3E),
    pack_range(0x11A47, 0x11A47),
    pack_range(0x11A51, 0x11A5B),
    pack_range(0x11A8A, 0x11A99),
    pack_range(0x11B60, 0x11B67),
    pack_range(0x11C2F, 0x11C36),
    pack_range(0x11C38, 0x11C3F),
    pack_range(0x11C92, 0x11CA7),
    pack_range(0x11CA9, 0x11CB6),
    pack_range(0x11D31, 0x11D36),
    pack_range(0x11D3A, 0x11D3A),
    pack_range(0x11D3C, 0x11D3D),
    pack_range(0x11D3F, 0x11D45),
    pack_range(0x11D47, 0x11D47),
    pack_range(0x11D8A, 0x11D8E),
    pack_range(0x11D90, 0x11D91),
    pack_range(0x11D93, 0x11D97),
    pack_range(0x11DF0, 0x11DF0),
    pack_range(0x11EF3, 0x11EF6),
    pack_range(0x11F00, 0x11F01),
    pack_range(0x11F03, 0x11F03),
    pack_range(0x11F34, 0x11F3A),
    pack_range(0x11F3E, 0x11F42),
    pack_range(0x11F5A, 0x11F5A),
    pack_range(0x13430, 0x13440),
    pack_range(0x13447, 0x13455),
    pack_range(0x1611E, 0x1612F),
    pack_range(0x16AF0, 0x16AF4),
    pack_range(0x16B30, 0x16B36),
    pack_range(0x16F4F, 0x16F4F),
    pack_range(0x16F51, 0x16F87),
    pack_range(0x16F8F, 0x16F92),
    pack_range(0x16FE4, 0x16FE4),
    pack_range(0x16FF0, 0x16FF1),
    pack_range(0x1BC9D, 0x1BC9E),
    pack_range(0x1BCA0, 0x1BCA3),
    pack_range(0x1CF00, 0x1CF2D),
    pack_range(0x1CF30, 0x1CF46),
    pack_range(0x1D127, 0x1D128),
    pack_range(0x1D165, 0x1D169),
    pack_range(0x1D16D, 0x1D182),
    pack_range(0x1D185, 0x1D18B),
    pack_range(0x1D1AA, 0x1D1AD),
    pack_range(0x1D242, 0x1D244),
    pack_range(0x1D250, 0x1D252),
    pack_range(0x1D25B, 0x1D25C),
    pack_range(0x1D25F, 0x1D25F),
    pack_range(0x1D280, 0x1D281),
    pack_range(0x1DA00, 0x1DA36),
    pack_range(0x1DA3B, 0x1DA6C),
    pack_range(0x1DA75, 0x1DA75),
    pack_range(0x1DA84, 0x1DA84),
    pack_range(0x1DA9B, 0x1DA9F),
    pack_range(0x1DAA1, 0x1DAAF),
    pack_range(0x1E000, 0x1E006),
    pack_range(0x1E008, 0x1E018),
    pack_range(0x1E01B, 0x1E021),
    pack_range(0x1E023, 0x1E024),
    pack_range(0x1E026, 0x1E02A),
    pack_range(0x1E08F, 0x1E08F),
    pack_range(0x1E130, 0x1E136),
    pack_range(0x1E2AE, 0x1E2AE),
    pack_range(0x1E2EC, 0x1E2EF),
    pack_range(0x1E4EC, 0x1E4EF),
    pack_range(0x1E5EE, 0x1E5EF),
    pack_range(0x1E6E3, 0x1E6E3),
    pack_range(0x1E6E6, 0x1E6E6),
    pack_range(0x1E6EE, 0x1E6EF),
    pack_range(0x1E6F5, 0x1E6F5),
    pack_range(0x1E8D0, 0x1E8D6),
    pack_range(0x1E944, 0x1E94A),
    pack_range(0xE0001, 0xE0001),
    pack_range(0xE0020, 0xE007F),
    pack_range(0xE0100, 0xE01EF),
];

/// The script of `c`; Common or Inherited for characters shared by scripts.
pub(crate) fn script(c: char) -> Script {
    harfrust::unicode::script(c as u32)
}

/// Whether text in `script` needs a shaper of its own: its letters join, reorder, compose or stack
/// marks.
pub(crate) fn is_complex(script: Script) -> bool {
    matches!(
        script,
        Script::ADLAM
            | Script::AHOM
            | Script::ARABIC
            | Script::BALINESE
            | Script::BATAK
            | Script::BENGALI
            | Script::BERIA_ERFE
            | Script::BHAIKSUKI
            | Script::BRAHMI
            | Script::BUGINESE
            | Script::BUHID
            | Script::CHAKMA
            | Script::CHAM
            | Script::CHORASMIAN
            | Script::CYPRO_MINOAN
            | Script::DEVANAGARI
            | Script::DIVES_AKURU
            | Script::DOGRA
            | Script::DUPLOYAN
            | Script::EGYPTIAN_HIEROGLYPHS
            | Script::ELYMAIC
            | Script::GARAY
            | Script::GRANTHA
            | Script::GUJARATI
            | Script::GUNJALA_GONDI
            | Script::GURMUKHI
            | Script::GURUNG_KHEMA
            | Script::HANIFI_ROHINGYA
            | Script::HANGUL
            | Script::HANUNOO
            | Script::HEBREW
            | Script::JAVANESE
            | Script::JURCHEN
            | Script::KAITHI
            | Script::KANNADA
            | Script::KAWI
            | Script::KAYAH_LI
            | Script::KHAROSHTHI
            | Script::KHITAN_SMALL_SCRIPT
            | Script::KHMER
            | Script::KHOJKI
            | Script::KHUDAWADI
            | Script::KIRAT_RAI
            | Script::LAO
            | Script::LEPCHA
            | Script::LIMBU
            | Script::MAHAJANI
            | Script::MAKASAR
            | Script::MALAYALAM
            | Script::MANDAIC
            | Script::MANICHAEAN
            | Script::MARCHEN
            | Script::MASARAM_GONDI
            | Script::MEDEFAIDRIN
            | Script::MEETEI_MAYEK
            | Script::MIAO
            | Script::MODI
            | Script::MONGOLIAN
            | Script::MULTANI
            | Script::MYANMAR
            | Script::NAG_MUNDARI
            | Script::NANDINAGARI
            | Script::NEWA
            | Script::NKO
            | Script::NYIAKENG_PUACHUE_HMONG
            | Script::OLD_SOGDIAN
            | Script::OLD_UYGHUR
            | Script::OL_ONAL
            | Script::ORIYA
            | Script::PAHAWH_HMONG
            | Script::PHAGS_PA
            | Script::PROTO_CUNEIFORM
            | Script::PSALTER_PAHLAVI
            | Script::REJANG
            | Script::SAURASHTRA
            | Script::SEAL
            | Script::SHARADA
            | Script::SIDDHAM
            | Script::SIDETIC
            | Script::SINHALA
            | Script::SOGDIAN
            | Script::SOYOMBO
            | Script::SUNDANESE
            | Script::SUNUWAR
            | Script::SYLOTI_NAGRI
            | Script::SYRIAC
            | Script::TAGALOG
            | Script::TAGBANWA
            | Script::TAI_LE
            | Script::TAI_THAM
            | Script::TAI_VIET
            | Script::TAI_YO
            | Script::TAKRI
            | Script::TAMIL
            | Script::TANGSA
            | Script::TELUGU
            | Script::THAI
            | Script::TIBETAN
            | Script::TIFINAGH
            | Script::TIRHUTA
            | Script::TODHRI
            | Script::TOLONG_SIKI
            | Script::TOTO
            | Script::TULU_TIGALARI
            | Script::VITHKUQI
            | Script::WANCHO
            | Script::YEZIDI
            | Script::ZANABAZAR_SQUARE
    )
}

/// Whether `script` belongs to no script of its own: Common or Inherited.
pub(crate) fn is_shared(script: Script) -> bool {
    script == Script::COMMON || script == Script::INHERITED
}

/// Whether `c` attaches to the character before it: a mark (`Mn`/`Me`/`Mc`), or a format
/// character (`Cf`) such as a joiner or variation selector.
pub(crate) fn attaches(c: char) -> bool {
    (c as u32) >= 0x00AD && in_packed_ranges(ATTACHES_RANGES, c)
}

/// Whether adjacent letters can be joined by the script's cursive shaping.
pub(super) fn connected(a: char, b: char) -> bool {
    if a.is_ascii() || b.is_ascii() || !a.is_alphabetic() || !b.is_alphabetic() {
        return false;
    }
    // Tatweel has Script=Common but takes part in joined Arabic lettering.
    let script = |c| {
        if c == '\u{0640}' {
            Script::ARABIC
        } else {
            self::script(c)
        }
    };
    let a = script(a);
    matches!(
        a,
        Script::ADLAM
            | Script::ARABIC
            | Script::CHORASMIAN
            | Script::HANIFI_ROHINGYA
            | Script::MANDAIC
            | Script::MANICHAEAN
            | Script::MONGOLIAN
            | Script::NKO
            | Script::OLD_UYGHUR
            | Script::PHAGS_PA
            | Script::PSALTER_PAHLAVI
            | Script::SOGDIAN
            | Script::SYRIAC
    ) && a == script(b)
}

/// Whether `c` is a letter or a digit.
pub(crate) fn is_letter_or_digit(c: char) -> bool {
    c.is_alphanumeric()
}

/// Whether `c` is in a block of CJK symbols, radicals, kana or compatibility forms.
pub(crate) fn in_cjk_block(c: char) -> bool {
    matches!(
        c as u32,
        // Radicals Supplement, Kangxi Radicals, Ideographic Description Characters.
        0x2E80..=0x2EFF | 0x2F00..=0x2FDF | 0x2FF0..=0x2FFF
            // Symbols and Punctuation, Hiragana, Katakana.
            | 0x3000..=0x30FF
            // Kanbun, Strokes, Enclosed Letters and Months, Compatibility.
            | 0x3190..=0x319F | 0x31C0..=0x31EF | 0x3200..=0x33FF
            // Vertical Forms, Compatibility Forms, Small Form Variants.
            | 0xFE10..=0xFE1F | 0xFE30..=0xFE6F
            // Enclosed Ideographic Supplement.
            | 0x1F200..=0x1F2FF
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn assert_valid_packed_table(ranges: &[u32], expected_count: usize) {
        let mut prev_end: Option<u32> = None;
        let mut total = 0usize;
        for &entry in ranges {
            let start = entry >> 11;
            let len = entry & 0x7FF;
            let end = start + len;
            assert!(end <= 0x10_FFFF, "range end out of Unicode range: {end:#X}");
            if let Some(prev) = prev_end {
                assert!(
                    start > prev + 1,
                    "ranges not strictly sorted/disjoint/merged: prev={prev:#X}, next={start:#X}"
                );
            }
            prev_end = Some(end);
            total += (end - start + 1) as usize;
        }
        assert_eq!(total, expected_count);

        // Exhaustive scan across all Unicode scalar values (0..=0x10FFFF).
        let mut matched = 0usize;
        for c in '\0'..=char::MAX {
            if in_packed_ranges(ranges, c) {
                matched += 1;
            }
        }
        assert_eq!(matched, expected_count);
    }

    #[test]
    fn attaches_table_covers_all_unicode_scalars() {
        assert_valid_packed_table(ATTACHES_RANGES, 2750);
        // Key attaching characters: soft hyphen, combining acute, ZWJ/ZWNJ, variation selectors,
        // BOM, Devanagari vowel sign, CJK voiced sound marks, tag characters.
        for c in [
            '\u{00AD}',
            '\u{0301}',
            '\u{064B}',
            '\u{093E}',
            '\u{200C}',
            '\u{200D}',
            '\u{20E3}',
            '\u{3099}',
            '\u{FE0E}',
            '\u{FE0F}',
            '\u{FEFF}',
            '\u{E0067}',
            '\u{E01EF}',
        ] {
            assert!(attaches(c), "expected attaches({c:?})");
        }
        // Key non-attaching characters: ASCII, space, CJK ideographs, emoji bases, punctuation.
        for c in [
            '\0',
            ' ',
            'A',
            '0',
            '-',
            '中',
            'あ',
            '😀',
            '。',
            '\u{10FFFF}',
        ] {
            assert!(!attaches(c), "expected !attaches({c:?})");
        }
    }

    #[test]
    fn is_letter_or_digit_handles_ascii_and_cjk() {
        for c in ['a', 'Z', '0', '9', '中', 'あ', '한', 'é', 'Ω', '١'] {
            assert!(is_letter_or_digit(c), "expected is_letter_or_digit({c:?})");
        }
        for c in [' ', '-', '.', '/', '。', '😀', '\u{200D}', '\u{FE0F}'] {
            assert!(
                !is_letter_or_digit(c),
                "expected !is_letter_or_digit({c:?})"
            );
        }
    }
}

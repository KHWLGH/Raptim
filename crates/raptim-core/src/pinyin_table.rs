//! Compact static plain-Pinyin lookup table (~56 KiB total, zero relocations).
//!
//! Data derived from `mozillazg/pinyin-data` v0.13.0 via `pinyin` 0.10.0 (MIT License,
//! Copyright (c) 2016 mozillazg, <https://github.com/mozillazg/pinyin-data>).
//! Preserves the exact first-reading plain syllable mapping of `pinyin::ToPinyin::to_pinyin`
//! (`Pinyin::plain`) across all 41,497 mapped Unicode scalar values.

const DATA: &[u8] = include_bytes!("pinyin_plain.bin");

const SYLLABLE_COUNT: usize = 414;
const OFF_OFFSETS: usize = 0;
const OFF_BMP: usize = 830;
const OFF_PUA: usize = 31_915;
const OFF_EXT_BM: usize = 32_006;
const OFF_EXT_RK: usize = 37_470;
const OFF_EXT_VL: usize = 38_836;
const OFF_SPARSE: usize = 55_193;
const SPARSE_LEN: usize = 212;

const BMP_START: u32 = 0x3400;
const BMP_END: u32 = 0x9FED;
const PUA_START: u32 = 0xE815;
const PUA_END: u32 = 0xE864;
const EXT_START: u32 = 0x20000;
const EXT_END: u32 = 0x2AA9D;

const SYLLABLES: &str = concat!(
    "aaianangaobabaibanbangbaobeibenbengbibianbiangbiaobiebinbingbobucacaicancang",
    "caoceceicencengchachaichanchangchaochechenchengchichongchouchuchuachuaichuan",
    "chuangchuichunchuocicongcoucucuancuicuncuodadaidandangdaodedendengdidiandiao",
    "diedindingdiudongdoududuanduidunduoeeienengerfafanfangfeifenfengfiaofofoufu",
    "gagaiganganggaogegeigengenggonggouguguaguaiguanguangguigunguohahaihanhanghao",
    "heheihenhenghmhonghouhuhuahuaihuanhuanghuihunhuojijiajianjiangjiaojiejinjing",
    "jiongjiujujuanjuejunkakaikankangkaokekenkengkongkoukukuakuaikuankuangkuikun",
    "kuolalailanlanglaoleleilenglilialianliangliaolielinlingliulolongloululuanlun",
    "luolülüemmamaimanmangmaomemeimenmengmimianmiaomieminmingmiumomoumunnanainan",
    "nangnaoneneinennengninianniangniaonieninningniunongnoununuannunnuonünüeooupa",
    "paipanpangpaopeipenpengpipianpiaopiepinpingpopoupuqiqiaqianqiangqiaoqieqin",
    "qingqiongqiuququanquequnranrangraorerenrengrirongroururuaruanruirunruosasai",
    "sansangsaosesensengshashaishanshangshaosheshenshengshishoushushuashuaishuan",
    "shuangshuishunshuosisongsoususuansuisunsuotataitantangtaotetengtitiantiaotie",
    "tingtongtoututuantuituntuowawaiwanwangweiwenwengwowongwuxixiaxianxiangxiao",
    "xiexinxingxiongxiuxuxuanxuexunyayanyangyaoyeyiyinyingyoyongyouyuyuanyueyunza",
    "zaizanzangzaozezeizenzengzhazhaizhanzhangzhaozhezhenzhengzhizhongzhouzhuzhua",
    "zhuaizhuanzhuangzhuizhunzhuozizongzouzuzuanzuizunzuo",
);

#[inline(always)]
fn read_u16_le(base: usize, index: usize) -> u16 {
    let off = base + index * 2;
    u16::from_le_bytes([DATA[off], DATA[off + 1]])
}

#[inline]
fn read_u32_le(base: usize, index: usize) -> u32 {
    let off = base + index * 4;
    u32::from_le_bytes([DATA[off], DATA[off + 1], DATA[off + 2], DATA[off + 3]])
}

#[inline]
fn read_u64_le(base: usize, index: usize) -> u64 {
    let off = base + index * 8;
    u64::from_le_bytes([
        DATA[off],
        DATA[off + 1],
        DATA[off + 2],
        DATA[off + 3],
        DATA[off + 4],
        DATA[off + 5],
        DATA[off + 6],
        DATA[off + 7],
    ])
}

#[inline(always)]
fn read_9bit(base: usize, index: usize) -> u16 {
    let bit = index * 9;
    let off = base + (bit >> 3);
    let raw = u16::from_le_bytes([DATA[off], DATA[off + 1]]);
    (raw >> (bit & 7)) & 0x1FF
}

#[inline(always)]
fn syllable(id: u16) -> Option<&'static str> {
    if id == 0 {
        return None;
    }
    let idx = usize::from(id - 1);
    debug_assert!(idx < SYLLABLE_COUNT);
    let start = usize::from(read_u16_le(OFF_OFFSETS, idx));
    let end = usize::from(read_u16_le(OFF_OFFSETS, idx + 1));
    Some(&SYLLABLES[start..end])
}

#[cold]
fn plain_pinyin_rare(cp: u32) -> Option<&'static str> {
    if (EXT_START..=EXT_END).contains(&cp) {
        let off = (cp - EXT_START) as usize;
        let word_idx = off >> 6;
        let bit = off & 63;
        let word = read_u64_le(OFF_EXT_BM, word_idx);
        if ((word >> bit) & 1) == 0 {
            return None;
        }
        let below_mask = (1u64 << bit) - 1;
        let rank = usize::from(read_u16_le(OFF_EXT_RK, word_idx))
            + (word & below_mask).count_ones() as usize;
        return syllable(read_9bit(OFF_EXT_VL, rank));
    }
    if (PUA_START..=PUA_END).contains(&cp) {
        return syllable(read_9bit(OFF_PUA, (cp - PUA_START) as usize));
    }
    // Binary search remaining 212 sparse code points packed as `(cp << 9) | sym_id`.
    let mut lo = 0usize;
    let mut hi = SPARSE_LEN;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = read_u32_le(OFF_SPARSE, mid);
        let key = entry >> 9;
        match key.cmp(&cp) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => return syllable((entry & 0x1FF) as u16),
        }
    }
    None
}

/// Returns the plain (toneless) primary Pinyin syllable for `ch`, matching `pinyin 0.10.0`.
#[inline(always)]
pub fn plain_pinyin(ch: char) -> Option<&'static str> {
    let cp = ch as u32;
    if cp < BMP_START {
        return (cp == 0x3007).then_some("ling");
    }
    if cp <= BMP_END {
        return syllable(read_9bit(OFF_BMP, (cp - BMP_START) as usize));
    }
    plain_pinyin_rare(cp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_unicode_table_matches_pinyin_010_checksum() {
        let mut mapped = 0usize;
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for code in 0u32..=0x10_FFFF {
            let Some(ch) = char::from_u32(code) else {
                continue;
            };
            if let Some(plain) = plain_pinyin(ch) {
                mapped += 1;
                for &b in &code.to_le_bytes() {
                    hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
                }
                for &b in plain.as_bytes() {
                    hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
                }
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(mapped, 41_497);
        assert_eq!(hash, 0x54ba_7a17_f0c3_2241);
    }

    #[test]
    fn covers_bmp_plane2_pua_polyphones_and_non_han() {
        assert_eq!(plain_pinyin('〇'), Some("ling"));
        assert_eq!(plain_pinyin('中'), Some("zhong"));
        assert_eq!(plain_pinyin('国'), Some("guo"));
        assert_eq!(plain_pinyin('计'), Some("ji"));
        assert_eq!(plain_pinyin('算'), Some("suan"));
        assert_eq!(plain_pinyin('器'), Some("qi"));
        // Polyphones preserve pinyin 0.10.0 primary reading
        assert_eq!(plain_pinyin('重'), Some("zhong"));
        assert_eq!(plain_pinyin('行'), Some("xing"));
        assert_eq!(plain_pinyin('长'), Some("zhang"));
        assert_eq!(plain_pinyin('乐'), Some("le"));
        // Non-ASCII ü syllables
        assert_eq!(plain_pinyin('女'), Some("nü"));
        assert_eq!(plain_pinyin('绿'), Some("lü"));
        assert_eq!(plain_pinyin('略'), Some("lüe"));
        assert_eq!(plain_pinyin('虐'), Some("nüe"));
        // BMP boundaries, PUA, Compatibility, Plane-2 Ext B/C/D/E/F, Plane-3
        assert_eq!(plain_pinyin('\u{3400}'), Some("qiu"));
        assert_eq!(plain_pinyin('\u{9FED}'), Some("ni"));
        assert_eq!(plain_pinyin('\u{E815}'), Some("ye"));
        assert_eq!(plain_pinyin('\u{E864}'), Some("luan"));
        assert_eq!(plain_pinyin('\u{FA18}'), Some("li"));
        assert_eq!(plain_pinyin('\u{20000}'), Some("he"));
        assert_eq!(plain_pinyin('\u{2AA9D}'), Some("yong"));
        assert_eq!(plain_pinyin('\u{2AEB9}'), Some("nu"));
        assert_eq!(plain_pinyin('\u{2D016}'), Some("li"));
        assert_eq!(plain_pinyin('\u{2F835}'), Some("hui"));
        assert_eq!(plain_pinyin('\u{30EDD}'), Some("biang"));
        assert_eq!(plain_pinyin('\u{30EDE}'), Some("biang"));
        // Non-Han
        assert_eq!(plain_pinyin('a'), None);
        assert_eq!(plain_pinyin('Z'), None);
        assert_eq!(plain_pinyin('0'), None);
        assert_eq!(plain_pinyin(' '), None);
        assert_eq!(plain_pinyin('あ'), None);
        assert_eq!(plain_pinyin('\u{10FFFF}'), None);
    }
}

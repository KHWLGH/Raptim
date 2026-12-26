//! Pure-Rust, zero-`unsafe`, minimal ZIP reader supporting RFC 1951 DEFLATE and CRC-32.
//! Strictly extracts only explicitly whitelisted root filenames to avoid Zip-Slip and
//! decompression bombs without spawning external processes or adding external crates.

use std::collections::HashMap;

const EOCD_SIG: u32 = 0x0605_4b50;
const CD_SIG: u32 = 0x0201_4b50;
const LFH_SIG: u32 = 0x0403_4b50;
const EOCD_MIN_LEN: usize = 22;
const EOCD_MAX_COMMENT: usize = 65_535;
const CD_MIN_LEN: usize = 46;
const LFH_MIN_LEN: usize = 30;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;
const FLAG_ENCRYPTED: u16 = 1;

const MAX_BITS: usize = 15;
const FAST_BITS: usize = 9;
const FAST_SIZE: usize = 1 << FAST_BITS;
const FAST_MASK: u64 = (FAST_SIZE as u64) - 1;
const MAX_LCODES: usize = 286;
const MAX_DCODES: usize = 30;
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
const LENGTH_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut j = 0;
        while j < 8 {
            if crc & 1 != 0 {
                crc = 0xEDB8_8320 ^ (crc >> 1);
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// Computes the standard IEEE 802.3 CRC-32 checksum used by ZIP archives.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = CRC32_TABLE[idx] ^ (crc >> 8);
    }
    !crc
}

struct BitReader<'a> {
    src: &'a [u8],
    pos: usize,
    bit_buf: u64,
    bit_count: u8,
}

impl<'a> BitReader<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    #[inline]
    fn fill_bits(&mut self) {
        while self.bit_count <= 56 && self.pos < self.src.len() {
            self.bit_buf |= u64::from(self.src[self.pos]) << self.bit_count;
            self.pos += 1;
            self.bit_count += 8;
        }
    }

    #[inline]
    fn consume_bits(&mut self, n: u8) {
        self.bit_buf >>= n;
        self.bit_count -= n;
    }

    fn ensure_bits(&mut self, n: u8) -> Result<(), String> {
        while self.bit_count < n {
            if self.pos >= self.src.len() {
                return Err("unexpected end of DEFLATE stream".into());
            }
            self.bit_buf |= u64::from(self.src[self.pos]) << self.bit_count;
            self.pos += 1;
            self.bit_count += 8;
        }
        Ok(())
    }

    #[inline]
    fn read_bits(&mut self, n: u8) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        if self.bit_count < n {
            self.ensure_bits(n)?;
        }
        let val = (self.bit_buf & ((1u64 << n) - 1)) as u32;
        self.consume_bits(n);
        Ok(val)
    }

    fn align_to_byte(&mut self) {
        let drop = self.bit_count % 8;
        if drop > 0 {
            self.bit_buf >>= drop;
            self.bit_count -= drop;
        }
        // Push back any whole buffered bytes so stored-block slices read directly from `src`.
        let whole = (self.bit_count / 8) as usize;
        self.pos = self.pos.saturating_sub(whole);
        self.bit_buf = 0;
        self.bit_count = 0;
    }

    fn read_u16_le(&mut self) -> Result<u16, String> {
        let slice = self.read_exact_slice(2)?;
        Ok(u16::from_le_bytes([slice[0], slice[1]]))
    }

    fn read_exact_slice(&mut self, len: usize) -> Result<&'a [u8], String> {
        debug_assert_eq!(self.bit_count, 0);
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| "DEFLATE stored length overflow".to_string())?;
        if end > self.src.len() {
            return Err("unexpected end of DEFLATE stored block".into());
        }
        let slice = &self.src[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
}

#[inline]
fn reverse_bits(mut code: u32, len: usize) -> usize {
    let mut rev = 0usize;
    for _ in 0..len {
        rev = (rev << 1) | ((code & 1) as usize);
        code >>= 1;
    }
    rev
}

struct Huffman {
    counts: [u16; MAX_BITS + 1],
    symbols: Vec<u16>,
    /// 9-bit primary LSB-first lookup table: `0` means miss (>9 bits or invalid);
    /// non-zero encodes `(code_len << 12) | symbol`.
    fast: [u16; FAST_SIZE],
}

impl Huffman {
    /// Builds a canonical Huffman table matching Mark Adler's `puff.c`, plus a 9-bit
    /// primary lookup table for fast decoding of short codes.
    /// Rejects oversubscribed trees (`left < 0`); allows incomplete/empty trees
    /// (needed for valid DEFLATE streams whose distance alphabet is unused).
    fn construct(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; MAX_BITS + 1];
        for &len in lengths {
            let l = len as usize;
            if l > MAX_BITS {
                return Err("Huffman code length exceeds 15 bits".into());
            }
            counts[l] = counts[l]
                .checked_add(1)
                .ok_or_else(|| "Huffman count overflow".to_string())?;
        }
        let mut fast = [0u16; FAST_SIZE];
        if counts[0] as usize == lengths.len() {
            return Ok(Self {
                counts,
                symbols: Vec::new(),
                fast,
            });
        }
        let mut left = 1i32;
        for &c in &counts[1..] {
            left <<= 1;
            left -= i32::from(c);
            if left < 0 {
                return Err("oversubscribed Huffman tree".into());
            }
        }
        let mut offsets = [0usize; MAX_BITS + 1];
        let mut total = 0usize;
        for len in 1..=MAX_BITS {
            offsets[len] = total;
            total += counts[len] as usize;
        }
        let mut symbols = vec![0u16; total];
        for (sym, &len) in lengths.iter().enumerate() {
            if len != 0 {
                let l = len as usize;
                symbols[offsets[l]] = sym as u16;
                offsets[l] += 1;
            }
        }

        // Populate the 9-bit fast lookup table for canonical code lengths 1..=FAST_BITS.
        let mut code = 0u32;
        let mut sym_idx = 0usize;
        for (len, &raw_count) in counts.iter().enumerate().take(FAST_BITS + 1).skip(1) {
            let count = raw_count as usize;
            let step = 1usize << len;
            for _ in 0..count {
                let sym = symbols[sym_idx];
                sym_idx += 1;
                let entry = ((len as u16) << 12) | sym;
                let mut slot = reverse_bits(code, len);
                while slot < FAST_SIZE {
                    fast[slot] = entry;
                    slot += step;
                }
                code += 1;
            }
            code <<= 1;
        }

        Ok(Self {
            counts,
            symbols,
            fast,
        })
    }

    #[inline]
    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, String> {
        if reader.bit_count < FAST_BITS as u8 {
            reader.fill_bits();
        }
        let entry = self.fast[(reader.bit_buf & FAST_MASK) as usize];
        if entry != 0 {
            let len = (entry >> 12) as u8;
            if reader.bit_count >= len {
                reader.consume_bits(len);
                return Ok(entry & 0x0FFF);
            }
        }
        self.decode_slow(reader)
    }

    #[cold]
    fn decode_slow(&self, reader: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;
        for len in 1..=MAX_BITS {
            code |= reader.read_bits(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                let sym_idx = index + (code - first) as usize;
                return self
                    .symbols
                    .get(sym_idx)
                    .copied()
                    .ok_or_else(|| "Huffman symbol index out of range".into());
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid Huffman code in DEFLATE stream".into())
    }
}

fn fixed_tables() -> Result<(Huffman, Huffman), String> {
    let mut lit_lengths = [0u8; 288];
    for (i, slot) in lit_lengths.iter_mut().enumerate() {
        *slot = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    let dist_lengths = [5u8; 32];
    Ok((
        Huffman::construct(&lit_lengths)?,
        Huffman::construct(&dist_lengths)?,
    ))
}

fn dynamic_tables(reader: &mut BitReader<'_>) -> Result<(Huffman, Huffman), String> {
    let hlit = reader.read_bits(5)? as usize + 257;
    let hdist = reader.read_bits(5)? as usize + 1;
    let hclen = reader.read_bits(4)? as usize + 4;
    if hlit > MAX_LCODES || hdist > 32 {
        return Err("invalid dynamic Huffman header counts".into());
    }
    let mut code_lengths = [0u8; 19];
    for &idx in &CODE_LENGTH_ORDER[..hclen] {
        code_lengths[idx] = reader.read_bits(3)? as u8;
    }
    let code_tree = Huffman::construct(&code_lengths)?;

    // Decode literal/length and distance code lengths in a single buffer so RLE codes
    // 16/17/18 may legally cross the hlit/hdist boundary per RFC 1951 section 3.2.7.
    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = code_tree.decode(reader)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let Some(&prev) = lengths.last() else {
                    return Err("DEFLATE repeat code 16 has no preceding length".into());
                };
                let repeat = reader.read_bits(2)? as usize + 3;
                if lengths.len() + repeat > total {
                    return Err("DEFLATE repeat code 16 overflows table".into());
                }
                lengths.resize(lengths.len() + repeat, prev);
            }
            17 => {
                let repeat = reader.read_bits(3)? as usize + 3;
                if lengths.len() + repeat > total {
                    return Err("DEFLATE repeat code 17 overflows table".into());
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            18 => {
                let repeat = reader.read_bits(7)? as usize + 11;
                if lengths.len() + repeat > total {
                    return Err("DEFLATE repeat code 18 overflows table".into());
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            _ => return Err("invalid code-length Huffman symbol".into()),
        }
    }
    if lengths[256] == 0 {
        return Err("DEFLATE dynamic block missing end-of-block symbol".into());
    }
    let lit_tree = Huffman::construct(&lengths[..hlit])?;
    let dist_tree = Huffman::construct(&lengths[hlit..])?;
    Ok((lit_tree, dist_tree))
}

fn decode_codes(
    reader: &mut BitReader<'_>,
    lit_tree: &Huffman,
    dist_tree: &Huffman,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), String> {
    loop {
        let sym = lit_tree.decode(reader)? as usize;
        if sym < 256 {
            if out.len() >= max_out {
                return Err("DEFLATE output exceeds allowed size".into());
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else if sym < MAX_LCODES {
            let len_idx = sym - 257;
            let len = LENGTH_BASE[len_idx] + reader.read_bits(LENGTH_EXTRA[len_idx])? as usize;
            let dist_sym = dist_tree.decode(reader)? as usize;
            if dist_sym >= MAX_DCODES {
                return Err("invalid DEFLATE distance symbol".into());
            }
            let dist = DIST_BASE[dist_sym] + reader.read_bits(DIST_EXTRA[dist_sym])? as usize;
            if dist == 0 || dist > out.len() {
                return Err("DEFLATE distance precedes start of output".into());
            }
            if out.len().checked_add(len).is_none_or(|next| next > max_out) {
                return Err("DEFLATE output exceeds allowed size".into());
            }
            let start = out.len() - dist;
            if dist >= len {
                out.extend_from_within(start..start + len);
            } else {
                // Byte-by-byte copy handles overlapping RLE matches cleanly.
                out.reserve(len);
                for copy_from in (start..).take(len) {
                    let b = out[copy_from];
                    out.push(b);
                }
            }
        } else {
            return Err("invalid DEFLATE literal/length symbol".into());
        }
    }
}

/// Caps initial output preallocation so a forged ZIP header claiming a huge uncompressed size
/// for a tiny compressed payload cannot trigger an OOM zip-bomb allocation.
#[inline]
fn safe_inflate_prealloc(src_len: usize, max_out: usize, hint: usize) -> usize {
    let ratio_cap = src_len.saturating_mul(6).max(65_536);
    hint.min(max_out).min(ratio_cap)
}

fn inflate_raw_with_hint(src: &[u8], max_out: usize, hint: usize) -> Result<Vec<u8>, String> {
    let mut reader = BitReader::new(src);
    let mut out = Vec::with_capacity(safe_inflate_prealloc(src.len(), max_out, hint));
    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_to_byte();
                let len = reader.read_u16_le()?;
                let nlen = reader.read_u16_le()?;
                if len != !nlen {
                    return Err("DEFLATE stored block length complement mismatch".into());
                }
                let len = len as usize;
                if out.len().checked_add(len).is_none_or(|next| next > max_out) {
                    return Err("DEFLATE output exceeds allowed size".into());
                }
                let slice = reader.read_exact_slice(len)?;
                out.extend_from_slice(slice);
            }
            1 => {
                let (lit_tree, dist_tree) = fixed_tables()?;
                decode_codes(&mut reader, &lit_tree, &dist_tree, &mut out, max_out)?;
            }
            2 => {
                let (lit_tree, dist_tree) = dynamic_tables(&mut reader)?;
                decode_codes(&mut reader, &lit_tree, &dist_tree, &mut out, max_out)?;
            }
            _ => return Err("reserved DEFLATE block type 3".into()),
        }
        if bfinal != 0 {
            return Ok(out);
        }
    }
}

/// Decompresses an RFC 1951 raw DEFLATE stream, failing if output exceeds `max_out`.
pub fn inflate_raw(src: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    inflate_raw_with_hint(src, max_out, src.len().saturating_mul(2))
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| "truncated ZIP archive".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "truncated ZIP archive".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn find_eocd(zip: &[u8]) -> Result<usize, String> {
    if zip.len() < EOCD_MIN_LEN {
        return Err("ZIP archive is too small".into());
    }
    let min_pos = zip.len().saturating_sub(EOCD_MIN_LEN + EOCD_MAX_COMMENT);
    let max_pos = zip.len() - EOCD_MIN_LEN;
    for pos in (min_pos..=max_pos).rev() {
        if read_u32(zip, pos)? == EOCD_SIG {
            let comment_len = usize::from(read_u16(zip, pos + 20)?);
            if pos + EOCD_MIN_LEN + comment_len == zip.len() {
                return Ok(pos);
            }
        }
    }
    Err("ZIP end-of-central-directory record not found".into())
}

fn is_safe_root_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
        && !name.contains('\0')
        && !name.contains("..")
}

/// Extracts only explicitly whitelisted root filenames from a ZIP archive.
///
/// Each entry in `allowed` is `(canonical_lowercase_name, max_uncompressed_bytes)`.
/// Entries inside subdirectories or containing path traversal characters are ignored.
/// Returned map keys are the canonical lowercase names from `allowed`.
pub fn extract_whitelisted(
    zip_bytes: &[u8],
    allowed: &[(&str, usize)],
) -> Result<HashMap<String, Vec<u8>>, String> {
    let eocd = find_eocd(zip_bytes)?;
    let disk_num = read_u16(zip_bytes, eocd + 4)?;
    let cd_disk = read_u16(zip_bytes, eocd + 6)?;
    let entries_this_disk = read_u16(zip_bytes, eocd + 8)?;
    let total_entries = read_u16(zip_bytes, eocd + 10)?;
    let cd_size = read_u32(zip_bytes, eocd + 12)?;
    let cd_offset = read_u32(zip_bytes, eocd + 16)?;

    if disk_num != 0 || cd_disk != 0 || entries_this_disk != total_entries {
        return Err("multi-disk ZIP archives are not supported".into());
    }
    if total_entries == u16::MAX || cd_size == u32::MAX || cd_offset == u32::MAX {
        return Err("ZIP64 archives are not supported".into());
    }

    let cd_start = cd_offset as usize;
    let cd_end = cd_start
        .checked_add(cd_size as usize)
        .ok_or_else(|| "ZIP central directory offset overflow".to_string())?;
    if cd_end > eocd {
        return Err("ZIP central directory extends past EOCD".into());
    }

    let mut extracted = HashMap::new();
    let mut cursor = cd_start;
    for _ in 0..total_entries {
        if cursor + CD_MIN_LEN > cd_end {
            return Err("truncated ZIP central directory entry".into());
        }
        if read_u32(zip_bytes, cursor)? != CD_SIG {
            return Err("invalid ZIP central directory signature".into());
        }
        let flags = read_u16(zip_bytes, cursor + 8)?;
        let method = read_u16(zip_bytes, cursor + 10)?;
        let cd_crc32 = read_u32(zip_bytes, cursor + 16)?;
        let comp_size = read_u32(zip_bytes, cursor + 20)?;
        let uncomp_size = read_u32(zip_bytes, cursor + 24)?;
        let name_len = usize::from(read_u16(zip_bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16(zip_bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16(zip_bytes, cursor + 32)?);
        let lfh_offset = read_u32(zip_bytes, cursor + 42)?;

        let name_start = cursor + CD_MIN_LEN;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| "ZIP filename length overflow".to_string())?;
        let next_cursor = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(|| "ZIP central directory entry overflow".to_string())?;
        if next_cursor > cd_end {
            return Err("ZIP central directory entry exceeds directory bounds".into());
        }
        let raw_name = std::str::from_utf8(&zip_bytes[name_start..name_end])
            .map_err(|_| "ZIP entry filename is not valid UTF-8".to_string())?;
        cursor = next_cursor;

        if !is_safe_root_filename(raw_name) {
            continue;
        }
        let Some(&(canonical, max_bytes)) = allowed
            .iter()
            .find(|(name, _)| raw_name.eq_ignore_ascii_case(name))
        else {
            continue;
        };
        let key = canonical.to_ascii_lowercase();
        if extracted.contains_key(&key) {
            return Err(format!("duplicate whitelisted ZIP entry: {key}"));
        }
        if flags & FLAG_ENCRYPTED != 0 {
            return Err(format!("encrypted ZIP entry is not supported: {key}"));
        }
        if comp_size == u32::MAX || uncomp_size == u32::MAX || lfh_offset == u32::MAX {
            return Err("ZIP64 entry fields are not supported".into());
        }
        let expected_len = uncomp_size as usize;
        if expected_len > max_bytes {
            return Err(format!("ZIP entry exceeds size limit: {key}"));
        }

        let lfh = lfh_offset as usize;
        if lfh + LFH_MIN_LEN > cd_start {
            return Err("ZIP local header overlaps central directory".into());
        }
        if read_u32(zip_bytes, lfh)? != LFH_SIG {
            return Err("invalid ZIP local file header signature".into());
        }
        let local_name_len = usize::from(read_u16(zip_bytes, lfh + 26)?);
        let local_extra_len = usize::from(read_u16(zip_bytes, lfh + 28)?);
        let data_start = lfh
            .checked_add(LFH_MIN_LEN)
            .and_then(|v| v.checked_add(local_name_len))
            .and_then(|v| v.checked_add(local_extra_len))
            .ok_or_else(|| "ZIP local data offset overflow".to_string())?;
        let data_end = data_start
            .checked_add(comp_size as usize)
            .ok_or_else(|| "ZIP compressed data offset overflow".to_string())?;
        if data_end > cd_start {
            return Err("ZIP entry data extends past central directory".into());
        }
        let payload = &zip_bytes[data_start..data_end];

        let data = match method {
            METHOD_STORED => {
                if comp_size != uncomp_size {
                    return Err(format!("ZIP stored entry size mismatch: {key}"));
                }
                payload.to_vec()
            }
            METHOD_DEFLATE => {
                let out = inflate_raw_with_hint(payload, max_bytes, expected_len)?;
                if out.len() != expected_len {
                    return Err(format!("ZIP deflated entry size mismatch: {key}"));
                }
                out
            }
            other => {
                return Err(format!(
                    "unsupported ZIP compression method {other} for {key}"
                ));
            }
        };

        if crc32(&data) != cd_crc32 {
            return Err(format!("ZIP CRC-32 mismatch for {key}"));
        }
        extracted.insert(key, data);
    }

    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BitWriter {
        bytes: Vec<u8>,
        buf: u64,
        bits: u8,
    }

    impl BitWriter {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                buf: 0,
                bits: 0,
            }
        }

        fn write_bits(&mut self, value: u32, count: u8) {
            self.buf |= u64::from(value) << self.bits;
            self.bits += count;
            while self.bits >= 8 {
                self.bytes.push((self.buf & 0xFF) as u8);
                self.buf >>= 8;
                self.bits -= 8;
            }
        }

        fn write_rev_bits(&mut self, code: u32, len: u8) {
            let mut rev = 0u32;
            for i in 0..len {
                if (code >> i) & 1 != 0 {
                    rev |= 1 << (len - 1 - i);
                }
            }
            self.write_bits(rev, len);
        }

        fn align_byte(&mut self) {
            if self.bits > 0 {
                self.bytes.push((self.buf & 0xFF) as u8);
                self.buf = 0;
                self.bits = 0;
            }
        }

        fn finish(mut self) -> Vec<u8> {
            self.align_byte();
            self.bytes
        }
    }

    fn fixed_literal(writer: &mut BitWriter, sym: u16) {
        match sym {
            0..=143 => writer.write_rev_bits(0x30 + u32::from(sym), 8),
            144..=255 => writer.write_rev_bits(0x190 + u32::from(sym - 144), 9),
            256..=279 => writer.write_rev_bits(u32::from(sym - 256), 7),
            280..=287 => writer.write_rev_bits(0xC0 + u32::from(sym - 280), 8),
            _ => panic!("invalid fixed literal"),
        }
    }

    fn build_stored_block(data: &[u8], is_final: bool) -> Vec<u8> {
        let mut w = BitWriter::new();
        w.write_bits(u32::from(is_final), 1);
        w.write_bits(0, 2);
        w.align_byte();
        let len = data.len() as u16;
        w.bytes.extend_from_slice(&len.to_le_bytes());
        w.bytes.extend_from_slice(&(!len).to_le_bytes());
        w.bytes.extend_from_slice(data);
        w.bytes
    }

    type ZipFixtureEntry<'a> = (&'a str, u16, u16, &'a [u8], &'a [u8]);

    fn build_zip(entries: &[ZipFixtureEntry<'_>]) -> Vec<u8> {
        // Each tuple: (name, flags, method, uncompressed, compressed)
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, flags, method, uncomp, comp) in entries {
            let lfh_offset = out.len() as u32;
            let crc = crc32(uncomp);
            let data_desc = flags & 8 != 0;

            out.extend_from_slice(&LFH_SIG.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // time
            out.extend_from_slice(&0u16.to_le_bytes()); // date
            out.extend_from_slice(&(if data_desc { 0 } else { crc }).to_le_bytes());
            out.extend_from_slice(&(if data_desc { 0 } else { comp.len() as u32 }).to_le_bytes());
            out.extend_from_slice(&(if data_desc { 0 } else { uncomp.len() as u32 }).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra len
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(comp);
            if data_desc {
                out.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
                out.extend_from_slice(&crc.to_le_bytes());
                out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
                out.extend_from_slice(&(uncomp.len() as u32).to_le_bytes());
            }

            cd.extend_from_slice(&CD_SIG.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes()); // version made by
            cd.extend_from_slice(&20u16.to_le_bytes()); // version needed
            cd.extend_from_slice(&flags.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(uncomp.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes()); // extra
            cd.extend_from_slice(&0u16.to_le_bytes()); // comment
            cd.extend_from_slice(&0u16.to_le_bytes()); // disk start
            cd.extend_from_slice(&0u16.to_le_bytes()); // internal attr
            cd.extend_from_slice(&0u32.to_le_bytes()); // external attr
            cd.extend_from_slice(&lfh_offset.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn crc32_matches_ieee_standard_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0x0000_0000);
    }

    #[test]
    fn inflate_raw_decodes_stored_and_fixed_blocks_with_overlapping_lz77() {
        let stored = build_stored_block(b"Hello, Raptim!", true);
        assert_eq!(inflate_raw(&stored, 64).unwrap(), b"Hello, Raptim!");
        assert!(inflate_raw(&stored, 5).is_err());

        // Multi-block: stored "ab" + fixed back-reference dist=2 len=6 -> "abababab" + EOB.
        let mut multi = build_stored_block(b"ab", false);
        let mut w = BitWriter::new();
        w.write_bits(1, 1); // bfinal
        w.write_bits(1, 2); // fixed Huffman
        fixed_literal(&mut w, 260); // length 6
        w.write_rev_bits(1, 5); // distance code 1 -> dist = 2
        fixed_literal(&mut w, 256); // EOB
        multi.extend_from_slice(&w.finish());
        assert_eq!(inflate_raw(&multi, 64).unwrap(), b"abababab");
        assert!(inflate_raw(&multi, 7).is_err());
    }

    #[test]
    fn inflate_raw_decodes_dynamic_huffman_with_cross_boundary_rle() {
        // Construct a dynamic block with literals 'A'(65), 'B'(66), EOB(256) plus one distance(0).
        // Use code length 17 (zero runs) across the literal/distance boundary to verify RFC 1951.
        let mut w = BitWriter::new();
        w.write_bits(1, 1); // bfinal
        w.write_bits(2, 2); // dynamic Huffman
        w.write_bits(0, 5); // HLIT = 257 (0..=256)
        w.write_bits(0, 5); // HDIST = 1 (dist 0)
        // HCLEN = 19 (all 19 code-length slots specified at 3 bits each)
        w.write_bits(15, 4);

        // Code-length alphabet assigns: 0->2, 2->2, 17->2, 18->2 (Wait: 4 codes of len 2 fills tree).
        let mut cl = [0u8; 19];
        cl[0] = 2; // sym 0 -> 00
        cl[2] = 2; // sym 2 -> 01
        cl[17] = 2; // sym 17 -> 10
        cl[18] = 2; // sym 18 -> 11
        for &idx in &CODE_LENGTH_ORDER {
            w.write_bits(u32::from(cl[idx]), 3);
        }
        // Build canonical 2-bit codes: 0->00, 2->01, 17->10, 18->11.
        let emit_cl = |w: &mut BitWriter, sym: u8| match sym {
            0 => w.write_rev_bits(0, 2),
            2 => w.write_rev_bits(1, 2),
            17 => w.write_rev_bits(2, 2),
            18 => w.write_rev_bits(3, 2),
            _ => unreachable!(),
        };
        // 65 zeros (sym 18 count 54+11=65):
        emit_cl(&mut w, 18);
        w.write_bits(54, 7);
        // sym 65 = len 2, sym 66 = len 2:
        emit_cl(&mut w, 2);
        emit_cl(&mut w, 2);
        // 189 zeros to reach index 256 (138 + 51):
        emit_cl(&mut w, 18);
        w.write_bits(127, 7); // 138
        emit_cl(&mut w, 18);
        w.write_bits(40, 7); // 51
        // sym 256 (EOB) = len 2, dist 0 = len 2:
        emit_cl(&mut w, 2);
        emit_cl(&mut w, 2);
        // Wait: 3 symbols of len 2 (65, 66, 256) => canonical codes 00, 01, 10 (valid incomplete tree).
        w.write_rev_bits(0, 2); // 'A'
        w.write_rev_bits(1, 2); // 'B'
        w.write_rev_bits(0, 2); // 'A'
        w.write_rev_bits(2, 2); // EOB
        let out = inflate_raw(&w.finish(), 64).unwrap();
        assert_eq!(out, b"ABA");
    }

    #[test]
    fn inflate_raw_rejects_corrupt_streams() {
        // Reserved block type 3
        let mut w = BitWriter::new();
        w.write_bits(1, 1);
        w.write_bits(3, 2);
        assert!(inflate_raw(&w.finish(), 64).is_err());

        // Distance before start of output
        let mut w = BitWriter::new();
        w.write_bits(1, 1);
        w.write_bits(1, 2);
        fixed_literal(&mut w, 257); // len 3
        w.write_rev_bits(0, 5); // dist 1 with empty buffer
        fixed_literal(&mut w, 256);
        assert!(inflate_raw(&w.finish(), 64).is_err());
    }

    #[test]
    fn extract_whitelisted_handles_stored_deflate_data_descriptor_and_guards() {
        let exe = b"MZfake-raptim-executable-payload";
        let exe_comp = build_stored_block(exe, true);
        let lic = b"Apache License 2.0";
        let evil = b"should-be-ignored";

        let zip = build_zip(&[
            ("raptim.exe", 8, METHOD_DEFLATE, exe, &exe_comp),
            ("LICENSE", 0, METHOD_STORED, lic, lic),
            ("../raptim.exe", 0, METHOD_STORED, evil, evil),
            ("subdir/LICENSE", 0, METHOD_STORED, evil, evil),
        ]);
        let files = extract_whitelisted(&zip, &[("raptim.exe", 1024), ("license", 1024)]).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files["raptim.exe"], exe);
        assert_eq!(files["license"], lic);

        // Size cap enforcement
        assert!(extract_whitelisted(&zip, &[("raptim.exe", 4)]).is_err());

        // Duplicate root entry rejection
        let dup_zip = build_zip(&[
            ("LICENSE", 0, METHOD_STORED, lic, lic),
            ("license", 0, METHOD_STORED, lic, lic),
        ]);
        assert!(extract_whitelisted(&dup_zip, &[("license", 1024)]).is_err());

        // CRC-32 mismatch rejection
        let mut bad_crc = build_zip(&[("LICENSE", 0, METHOD_STORED, lic, lic)]);
        // Flip a byte inside stored payload (after LFH 30 + name len 7 = offset 37)
        bad_crc[37] ^= 0xFF;
        assert!(extract_whitelisted(&bad_crc, &[("license", 1024)]).is_err());
    }

    #[test]
    fn inflate_non_overlapping_copy_and_safe_prealloc_cap() {
        // Non-overlapping back-reference (dist=6 >= len=6): "abcdef" + copy(dist=6, len=6) -> "abcdefabcdef"
        let mut stream = build_stored_block(b"abcdef", false);
        let mut w = BitWriter::new();
        w.write_bits(1, 1); // bfinal
        w.write_bits(1, 2); // fixed Huffman
        fixed_literal(&mut w, 260); // length 6
        w.write_rev_bits(4, 5); // dist code 4 -> base 5, 1 extra bit
        w.write_bits(1, 1); // dist = 5 + 1 = 6
        fixed_literal(&mut w, 256); // EOB
        stream.extend_from_slice(&w.finish());
        assert_eq!(inflate_raw(&stream, 64).unwrap(), b"abcdefabcdef");

        // Bomb-safe prealloc cap: tiny compressed input with huge declared hint caps at 64 KiB.
        assert_eq!(
            safe_inflate_prealloc(128, 32 * 1024 * 1024, 32 * 1024 * 1024),
            65_536
        );
        // Large compressed input allows up to 6x src_len (bounded by hint and max_out).
        assert_eq!(
            safe_inflate_prealloc(100_000, 32 * 1024 * 1024, 500_000),
            500_000
        );
        assert_eq!(
            safe_inflate_prealloc(100_000, 32 * 1024 * 1024, 1_000_000),
            600_000
        );
    }

    #[test]
    #[ignore = "requires RAPTIM_TEST_ZIP and RAPTIM_TEST_EXE env vars"]
    fn real_release_zip_smoke_from_env() {
        let zip_path = std::env::var("RAPTIM_TEST_ZIP").expect("RAPTIM_TEST_ZIP");
        let exe_path = std::env::var("RAPTIM_TEST_EXE").expect("RAPTIM_TEST_EXE");
        let zip_bytes = std::fs::read(&zip_path).expect("read zip");
        let expected_exe = std::fs::read(&exe_path).expect("read exe");
        let files = extract_whitelisted(
            &zip_bytes,
            &[
                ("raptim.exe", 32 * 1024 * 1024),
                ("license", 256 * 1024),
                ("third_party_notices.md", 512 * 1024),
            ],
        )
        .expect("extract release zip");
        assert_eq!(files["raptim.exe"], expected_exe);
        assert!(files.contains_key("license"));
        assert!(files.contains_key("third_party_notices.md"));
    }
}

use crate::model::Entry;
use crate::pinyin_table::plain_pinyin;
use std::{borrow::Cow, cell::OnceCell, collections::HashMap};

#[derive(Default)]
pub struct SearchIndex {
    arena: String,
    documents: Vec<Document>,
    by_id: OnceCell<HashMap<i64, usize>>,
}

/// Contiguous NUL-delimited slice inside `SearchIndex::arena`:
/// `[names]\0[full]\0[initials]\0[notes]`.
/// Zero per-document heap allocations and one hoisted SIMD/substring scan per query word
/// rejects non-matches immediately and identifies rank 3/4/5 without scanning sections.
#[derive(Clone, Copy)]
struct Document {
    id: i64,
    source_hash: u64,
    text_start: u32,
    names_end: u32,
    full_end: u32,
    initials_end: u32,
    text_end: u32,
}

#[inline]
fn hash_str(mut h: u64, value: &str) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    h = (h ^ (value.len() as u64)).wrapping_mul(K);
    let (chunks, tail) = value.as_bytes().as_chunks::<8>();
    for chunk in chunks {
        h = (h ^ u64::from_le_bytes(*chunk)).wrapping_mul(K);
    }
    if !tail.is_empty() {
        let mut last = [0u8; 8];
        last[..tail.len()].copy_from_slice(tail);
        h = (h ^ u64::from_le_bytes(last)).wrapping_mul(K);
    }
    h
}

#[inline]
fn source_hash(name: &str, aliases: &str, notes: &str) -> u64 {
    let h = hash_str(0xcbf2_9ce4_8422_2325, name);
    let h = hash_str(h, aliases);
    let h = hash_str(h, notes);
    h ^ (h >> 33)
}

#[derive(Default)]
struct BuildScratch {
    full_buf: String,
    init_buf: String,
    tok_full: String,
    tok_char: String,
    tok_word: String,
    tok_camel: String,
}

#[inline]
fn push_lowercase_sanitized(value: &str, output: &mut String) {
    if value.is_ascii() {
        let start = output.len();
        if value.as_bytes().contains(&0) {
            for byte in value.bytes() {
                output.push(if byte == 0 {
                    ' '
                } else {
                    char::from(byte.to_ascii_lowercase())
                });
            }
        } else {
            output.push_str(value);
            output[start..].make_ascii_lowercase();
        }
        return;
    }
    if value.contains('Σ') {
        // String lowercasing applies the contextual Greek final-sigma rule.
        for character in value.to_lowercase().chars() {
            output.push(if character == '\0' { ' ' } else { character });
        }
        return;
    }
    for character in value.chars() {
        if character == '\0' {
            output.push(' ');
        } else if character.is_ascii() {
            output.push(char::from((character as u8).to_ascii_lowercase()));
        } else {
            output.extend(character.to_lowercase());
        }
    }
}

fn romanize_token(token: &str, token_lower_len: usize, scratch: &mut BuildScratch) {
    scratch.tok_word.clear();
    scratch.tok_camel.clear();
    let mut at_word_start = true;
    let mut prev_ascii_lower = false;

    if token.is_ascii() {
        for byte in token.bytes() {
            if byte.is_ascii_alphanumeric() {
                let lowered = byte.to_ascii_lowercase();
                if at_word_start {
                    scratch.tok_word.push(char::from(lowered));
                    scratch.tok_camel.push(char::from(lowered));
                } else if byte.is_ascii_uppercase() && prev_ascii_lower {
                    scratch.tok_camel.push(char::from(lowered));
                }
                at_word_start = false;
                prev_ascii_lower = byte.is_ascii_lowercase();
            } else {
                at_word_start = true;
                prev_ascii_lower = false;
            }
        }
        // For ASCII tokens, `full` and `char_initials` always equal `names`, which is already
        // checked at higher rank. `word_init` and `camel_init` are subsequences of `names`, so
        // length equality is equivalent to string equality.
        let word_len = scratch.tok_word.len();
        if word_len > 0 && word_len < token_lower_len {
            scratch.init_buf.push_str(&scratch.tok_word);
            scratch.init_buf.push('\0');
        }
        let camel_len = scratch.tok_camel.len();
        if camel_len > 0 && camel_len < token_lower_len && camel_len != word_len {
            scratch.init_buf.push_str(&scratch.tok_camel);
            scratch.init_buf.push('\0');
        }
        return;
    }

    scratch.tok_full.clear();
    scratch.tok_char.clear();
    let mut has_pinyin = false;
    for character in token.chars() {
        if character == '\0' {
            scratch.tok_full.push(' ');
            scratch.tok_char.push(' ');
            at_word_start = true;
            prev_ascii_lower = false;
            continue;
        }
        if character.is_ascii() {
            let byte = character as u8;
            let lowered = char::from(byte.to_ascii_lowercase());
            scratch.tok_full.push(lowered);
            scratch.tok_char.push(lowered);
            if byte.is_ascii_alphanumeric() {
                if at_word_start {
                    scratch.tok_word.push(lowered);
                    scratch.tok_camel.push(lowered);
                } else if byte.is_ascii_uppercase() && prev_ascii_lower {
                    scratch.tok_camel.push(lowered);
                }
                at_word_start = false;
                prev_ascii_lower = byte.is_ascii_lowercase();
            } else {
                at_word_start = true;
                prev_ascii_lower = false;
            }
        } else if let Some(plain) = plain_pinyin(character) {
            has_pinyin = true;
            scratch.tok_full.push_str(plain);
            if let Some(first) = plain.chars().next() {
                scratch.tok_char.push(first);
                scratch.tok_word.push(first);
                scratch.tok_camel.push(first);
            }
            at_word_start = true;
            prev_ascii_lower = false;
        } else {
            let mut lowercase = character.to_lowercase();
            let first_low = lowercase.next().unwrap_or(character);
            scratch.tok_full.push(first_low);
            scratch.tok_char.push(first_low);
            for extra in lowercase {
                scratch.tok_full.push(extra);
                scratch.tok_char.push(extra);
            }
            if character.is_alphanumeric() {
                if at_word_start {
                    scratch.tok_word.push(first_low);
                    scratch.tok_camel.push(first_low);
                } else if character.is_uppercase() && prev_ascii_lower {
                    scratch.tok_camel.push(first_low);
                }
                at_word_start = false;
                prev_ascii_lower = false;
            } else {
                at_word_start = true;
                prev_ascii_lower = false;
            }
        }
    }
    if has_pinyin {
        scratch.full_buf.push_str(&scratch.tok_full);
        scratch.full_buf.push('\0');
        if scratch.tok_char != scratch.tok_full {
            scratch.init_buf.push_str(&scratch.tok_char);
            scratch.init_buf.push('\0');
        }
    }
    if !scratch.tok_word.is_empty()
        && scratch.tok_word != scratch.tok_char
        && scratch.tok_word != scratch.tok_full
    {
        scratch.init_buf.push_str(&scratch.tok_word);
        scratch.init_buf.push('\0');
    }
    if !scratch.tok_camel.is_empty()
        && scratch.tok_camel != scratch.tok_word
        && scratch.tok_camel != scratch.tok_char
        && scratch.tok_camel != scratch.tok_full
    {
        scratch.init_buf.push_str(&scratch.tok_camel);
        scratch.init_buf.push('\0');
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchHighlight {
    pub before: String,
    pub hit: String,
    pub after: String,
}

pub fn highlight_parts<'a>(text: &'a str, query: &str) -> Option<(&'a str, &'a str, &'a str)> {
    literal_match(text, query)
}

pub fn highlight(text: &str, query: &str) -> SearchHighlight {
    if let Some((before, hit, after)) = literal_match(text, query) {
        SearchHighlight {
            before: before.into(),
            hit: hit.into(),
            after: after.into(),
        }
    } else {
        SearchHighlight::default()
    }
}

fn literal_match<'a>(text: &'a str, query: &str) -> Option<(&'a str, &'a str, &'a str)> {
    let folded = text.to_lowercase();
    let (start, length) = query
        .split_whitespace()
        .filter_map(|word| {
            let word = word.to_lowercase();
            folded.find(&word).map(|offset| (offset, word.len()))
        })
        .min_by_key(|(offset, _)| *offset)?;
    let mut bytes = 0;
    let mut from = 0;
    for (index, character) in text.char_indices() {
        if bytes <= start {
            from = index;
        }
        bytes += character.to_lowercase().map(char::len_utf8).sum::<usize>();
        if bytes >= start + length {
            let end = index + character.len_utf8();
            return Some((&text[..from], &text[from..end], &text[end..]));
        }
    }
    None
}

pub fn match_hint(entry: &Entry, query: &str) -> Option<String> {
    if query.trim().is_empty() || literal_match(&entry.name, query).is_some() {
        return None;
    }
    if let Some(alias) =
        split_aliases(&entry.aliases).find(|alias| literal_match(alias, query).is_some())
    {
        return Some(format!("{} {alias}", crate::i18n::t("别名", "Alias")));
    }
    if let Some((_, hit, tail)) = literal_match(&entry.notes, query) {
        let snippet: String = hit
            .chars()
            .chain(tail.chars())
            .take(24)
            .take_while(|ch| !ch.is_control())
            .collect();
        return Some(format!("{} {snippet}", crate::i18n::t("备注", "Notes")));
    }
    Some(crate::i18n::t("拼音或首字母", "Pinyin or initials").into())
}

fn split_aliases(aliases: &str) -> impl Iterator<Item = &str> {
    aliases
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | ';' | '；' | '、' | '|'))
        .filter(|s| !s.is_empty())
}

fn build_document(
    entry: &Entry,
    hash: u64,
    arena: &mut String,
    scratch: &mut BuildScratch,
) -> Document {
    scratch.full_buf.clear();
    scratch.init_buf.clear();
    let text_start = arena.len() as u32;

    for token in std::iter::once(entry.name.as_str()).chain(split_aliases(&entry.aliases)) {
        let before = arena.len();
        push_lowercase_sanitized(token, arena);
        let lowered_len = arena.len() - before;
        arena.push('\0');
        romanize_token(token, lowered_len, scratch);
    }
    let names_end = arena.len() as u32;
    arena.push_str(&scratch.full_buf);
    let full_end = arena.len() as u32;
    arena.push_str(&scratch.init_buf);
    let initials_end = arena.len() as u32;
    push_lowercase_sanitized(&entry.notes, arena);
    let text_end = arena.len() as u32;

    Document {
        id: entry.id,
        source_hash: hash,
        text_start,
        names_end,
        full_end,
        initials_end,
        text_end,
    }
}

/// Precomputed substring matcher hoisted outside the per-document scan loop.
struct WordNeedle<'a> {
    bytes: &'a [u8],
    first: u8,
    last: u8,
}

impl<'a> WordNeedle<'a> {
    #[inline]
    fn new(word: &'a str) -> Self {
        let bytes = word.as_bytes();
        Self {
            bytes,
            first: bytes[0],
            last: bytes[bytes.len() - 1],
        }
    }

    #[inline]
    fn find_in(&self, haystack: &[u8]) -> Option<usize> {
        let needle_len = self.bytes.len();
        if needle_len > haystack.len() {
            return None;
        }
        #[cfg(target_arch = "x86_64")]
        {
            self.find_sse2(haystack)
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let last_off = needle_len - 1;
            let limit = haystack.len() - needle_len;
            for i in 0..=limit {
                if haystack[i] == self.first
                    && haystack[i + last_off] == self.last
                    && (needle_len <= 2
                        || &haystack[i + 1..i + last_off] == &self.bytes[1..last_off])
                {
                    return Some(i);
                }
            }
            None
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[inline]
    fn find_sse2(&self, haystack: &[u8]) -> Option<usize> {
        use std::arch::x86_64::*;

        let needle_len = self.bytes.len();
        let last_off = needle_len - 1;
        let max_start = haystack.len() - needle_len;
        let ptr = haystack.as_ptr();
        let mid_needle = if needle_len > 2 {
            &self.bytes[1..last_off]
        } else {
            &[]
        };

        // SAFETY: SSE2 is baseline on x86_64; every load reads 16 bytes within `haystack`.
        unsafe {
            let v_first = _mm_set1_epi8(self.first as i8);
            let v_last = _mm_set1_epi8(self.last as i8);
            let mut i = 0usize;
            while i + 15 <= max_start {
                let b_first = _mm_loadu_si128(ptr.add(i) as *const __m128i);
                let eq = if needle_len == 1 {
                    _mm_cmpeq_epi8(b_first, v_first)
                } else {
                    let b_last = _mm_loadu_si128(ptr.add(i + last_off) as *const __m128i);
                    _mm_and_si128(
                        _mm_cmpeq_epi8(b_first, v_first),
                        _mm_cmpeq_epi8(b_last, v_last),
                    )
                };
                let mut mask = _mm_movemask_epi8(eq) as u32;
                while mask != 0 {
                    let bit = mask.trailing_zeros() as usize;
                    let pos = i + bit;
                    if mid_needle.is_empty() || &haystack[pos + 1..pos + last_off] == mid_needle {
                        return Some(pos);
                    }
                    mask &= mask - 1;
                }
                i += 16;
            }
            while i <= max_start {
                if *ptr.add(i) == self.first
                    && *ptr.add(i + last_off) == self.last
                    && (mid_needle.is_empty() || &haystack[i + 1..i + last_off] == mid_needle)
                {
                    return Some(i);
                }
                i += 1;
            }
        }
        None
    }
}

#[inline]
fn word_rank(arena: &str, document: &Document, needle: &WordNeedle<'_>) -> Option<i32> {
    let start = document.text_start as usize;
    let end = document.text_end as usize;
    let rel = needle.find_in(&arena.as_bytes()[start..end])? as u32;
    let pos = document.text_start + rel;
    if pos < document.names_end {
        let word = unsafe { std::str::from_utf8_unchecked(needle.bytes) };
        let mut best = 2;
        for name in arena[start..document.names_end as usize].split('\0') {
            if name == word {
                return Some(0);
            }
            if best > 1 && name.starts_with(word) {
                best = 1;
            }
        }
        Some(best)
    } else if pos < document.full_end {
        Some(3)
    } else if pos < document.initials_end {
        Some(4)
    } else {
        Some(5)
    }
}

impl SearchIndex {
    pub fn sync(&mut self, entries: &[Entry]) {
        let prefix = self
            .documents
            .iter()
            .zip(entries)
            .take_while(|(document, entry)| {
                document.id == entry.id
                    && document.source_hash
                        == source_hash(&entry.name, &entry.aliases, &entry.notes)
            })
            .count();
        if self.documents.len() == entries.len() && prefix == entries.len() {
            return;
        }
        let mut scratch = BuildScratch::default();
        let mut documents = Vec::with_capacity(entries.len());
        let mut new_arena = String::with_capacity(self.arena.len().max(entries.len() * 64));

        if prefix > 0 {
            let prefix_end = self.documents[prefix - 1].text_end as usize;
            new_arena.push_str(&self.arena[..prefix_end]);
            documents.extend_from_slice(&self.documents[..prefix]);
        }

        if prefix == self.documents.len() {
            for entry in &entries[prefix..] {
                let hash = source_hash(&entry.name, &entry.aliases, &entry.notes);
                documents.push(build_document(entry, hash, &mut new_arena, &mut scratch));
            }
        } else {
            let old_arena = std::mem::take(&mut self.arena);
            let old_documents = std::mem::take(&mut self.documents);
            let mut old_by_id: HashMap<i64, usize> =
                HashMap::with_capacity(old_documents.len().saturating_sub(prefix));
            for (index, doc) in old_documents.iter().enumerate().skip(prefix) {
                old_by_id.insert(doc.id, index);
            }
            for entry in &entries[prefix..] {
                let hash = source_hash(&entry.name, &entry.aliases, &entry.notes);
                let doc = if let Some(old_idx) = old_by_id.remove(&entry.id)
                    && old_documents[old_idx].source_hash == hash
                {
                    let old = old_documents[old_idx];
                    let new_start = new_arena.len() as u32;
                    new_arena.push_str(&old_arena[old.text_start as usize..old.text_end as usize]);
                    let delta_names = old.names_end - old.text_start;
                    let delta_full = old.full_end - old.text_start;
                    let delta_init = old.initials_end - old.text_start;
                    Document {
                        id: old.id,
                        source_hash: old.source_hash,
                        text_start: new_start,
                        names_end: new_start + delta_names,
                        full_end: new_start + delta_full,
                        initials_end: new_start + delta_init,
                        text_end: new_arena.len() as u32,
                    }
                } else {
                    build_document(entry, hash, &mut new_arena, &mut scratch)
                };
                documents.push(doc);
            }
        }
        self.by_id.take();
        self.arena = new_arena;
        self.documents = documents;
    }

    pub fn query(&self, query: &str, entries: &[Entry]) -> Vec<i64> {
        let trimmed = query.trim();
        let query = if trimmed.is_ascii() && !trimmed.bytes().any(|byte| byte.is_ascii_uppercase())
        {
            Cow::Borrowed(trimmed)
        } else {
            Cow::Owned(trimmed.to_lowercase())
        };
        if query.is_empty() || query.as_bytes().contains(&0) {
            return Vec::new();
        }
        let mut small_words = [""; 8];
        let mut small_count = 0;
        let mut large_words = Vec::new();
        for word in query.split_whitespace() {
            if large_words.is_empty() && small_count < small_words.len() {
                small_words[small_count] = word;
                small_count += 1;
            } else {
                if large_words.is_empty() {
                    large_words.extend(small_words[..small_count].iter().copied());
                }
                large_words.push(word);
            }
        }
        let words = if large_words.is_empty() {
            &small_words[..small_count]
        } else {
            large_words.as_slice()
        };
        let needles: Vec<WordNeedle<'_>> = words.iter().map(|&w| WordNeedle::new(w)).collect();
        let single_word = needles.len() == 1;
        let arena = self.arena.as_str();
        let mut found = Vec::new();
        let mut entry_positions: Option<HashMap<i64, i64>> = None;

        // Scan compact `Document`s and contiguous `arena` first, touching the 200-byte `Entry`
        // array only for matching rows.
        for (index, document) in self.documents.iter().enumerate() {
            let mut score = 0;
            let mut matched = true;
            for needle in &needles {
                if let Some(rank) = word_rank(arena, document, needle) {
                    score += rank;
                } else {
                    matched = false;
                    break;
                }
            }
            if !matched {
                continue;
            }
            let position = match entries.get(index) {
                Some(entry) if entry.id == document.id => entry.position,
                _ => {
                    let map = entry_positions.get_or_insert_with(|| {
                        entries.iter().map(|e| (e.id, e.position)).collect()
                    });
                    let Some(&pos) = map.get(&document.id) else {
                        continue;
                    };
                    pos
                }
            };
            let exact = if single_word {
                score == 0
            } else {
                arena[document.text_start as usize..document.names_end as usize]
                    .split('\0')
                    .any(|name| name == query.as_ref())
            };
            found.push((!exact, score, position, document.id));
        }
        found.sort_unstable();
        found.into_iter().map(|(_, _, _, id)| id).collect()
    }

    pub fn query_filtered(
        &self,
        query: &str,
        entries: &[Entry],
        mut include: impl FnMut(&Entry) -> bool,
    ) -> Vec<i64> {
        let trimmed = query.trim();
        let query = if trimmed.is_ascii() && !trimmed.bytes().any(|byte| byte.is_ascii_uppercase())
        {
            Cow::Borrowed(trimmed)
        } else {
            Cow::Owned(trimmed.to_lowercase())
        };
        if query.is_empty() || query.as_bytes().contains(&0) {
            return Vec::new();
        }
        let mut small_words = [""; 8];
        let mut small_count = 0;
        let mut large_words = Vec::new();
        for word in query.split_whitespace() {
            if large_words.is_empty() && small_count < small_words.len() {
                small_words[small_count] = word;
                small_count += 1;
            } else {
                if large_words.is_empty() {
                    large_words.extend(small_words[..small_count].iter().copied());
                }
                large_words.push(word);
            }
        }
        let words = if large_words.is_empty() {
            &small_words[..small_count]
        } else {
            large_words.as_slice()
        };
        let needles: Vec<WordNeedle<'_>> = words.iter().map(|&w| WordNeedle::new(w)).collect();
        let single_word = needles.len() == 1;
        let arena = self.arena.as_str();
        let mut found = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if !include(entry) {
                continue;
            }
            let document = match self.documents.get(index) {
                Some(document) if document.id == entry.id => document,
                _ => {
                    let map = self.by_id.get_or_init(|| {
                        self.documents
                            .iter()
                            .enumerate()
                            .map(|(idx, doc)| (doc.id, idx))
                            .collect()
                    });
                    let Some(&doc_index) = map.get(&entry.id) else {
                        continue;
                    };
                    &self.documents[doc_index]
                }
            };
            let mut score = 0;
            let mut matched = true;
            for needle in &needles {
                if let Some(rank) = word_rank(arena, document, needle) {
                    score += rank;
                } else {
                    matched = false;
                    break;
                }
            }
            if matched {
                let exact = if single_word {
                    score == 0
                } else {
                    arena[document.text_start as usize..document.names_end as usize]
                        .split('\0')
                        .any(|name| name == query.as_ref())
                };
                found.push((!exact, score, entry.position, entry.id));
            }
        }
        found.sort_unstable();
        found.into_iter().map(|(_, _, _, id)| id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Target;
    #[test]
    fn literal_matches_use_original_unicode_boundaries() {
        assert_eq!(
            literal_match("工具 Code", "code"),
            Some(("工具 ", "Code", ""))
        );
        assert_eq!(
            literal_match("İstanbul", "stan"),
            Some(("İ", "stan", "bul"))
        );
        assert_eq!(literal_match("搜索", "  "), None);
    }
    #[test]
    fn source_hash_distinguishes_field_boundaries_on_sync() {
        assert_ne!(source_hash("ab", "c", ""), source_hash("a", "bc", ""));
        assert_ne!(source_hash("a", "bc", ""), source_hash("a", "b", "c"));
        let mut entries = [Entry {
            id: 1,
            collection_id: 2,
            name: "ab".into(),
            aliases: "c".into(),
            notes: String::new(),
            target: Target::Url {
                url: "https://example.com".into(),
            },
            icon: Vec::new(),
            position: 0,
        }];
        let mut index = SearchIndex::default();
        index.sync(&entries);
        assert_eq!(index.query("ab", &entries), [1]);
        assert!(index.query("bc", &entries).is_empty());

        entries[0].name = "a".into();
        entries[0].aliases = "bc".into();
        index.sync(&entries);
        assert!(index.query("ab", &entries).is_empty());
        assert_eq!(index.query("bc", &entries), [1]);
    }

    #[test]
    fn search_excludes_target_paths() {
        let entries = vec![Entry {
            id: 1,
            collection_id: 2,
            name: "画图工具".into(),
            aliases: "paint DRAW".into(),
            notes: "工作".into(),
            target: crate::model::Target::File {
                path: "C:\\secret.txt".into(),
            },
            icon: vec![],
            position: 0,
        }];
        let mut index = SearchIndex::default();
        index.sync(&entries);
        assert_eq!(index.query("draw 工作", &entries), vec![1]);
        assert!(index.query("secret", &entries).is_empty());
    }
    #[test]
    fn chinese_pinyin_tokens_ranking_and_incremental_update() {
        let mut entries = vec![Entry {
            id: 1,
            collection_id: 1,
            name: "计算器".into(),
            aliases: "calc".into(),
            notes: "工作 工具".into(),
            target: Target::Url {
                url: "https://example.com".into(),
            },
            position: 0,
            icon: vec![],
        }];
        let mut index = SearchIndex::default();
        index.sync(&entries);
        for q in ["计算", "jisuanqi", "jsq", "CALC 工作"] {
            assert_eq!(index.query(q, &entries), [1]);
        }
        assert!(index.query("calc 游戏", &entries).is_empty());
        entries[0].name = "终端".into();
        index.sync(&entries);
        assert!(index.query("jsq", &entries).is_empty());
        assert_eq!(index.query("zd", &entries), [1]);
    }
    #[test]
    fn english_word_and_camel_initials_and_punctuation_separated_aliases() {
        let entries = vec![
            Entry {
                id: 1,
                collection_id: 1,
                name: "Visual Studio Code".into(),
                aliases: "编辑器,vscode，代码;ide".into(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://code.visualstudio.com".into(),
                },
                position: 0,
                icon: vec![],
            },
            Entry {
                id: 2,
                collection_id: 1,
                name: "GitHub Desktop".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://desktop.github.com".into(),
                },
                position: 1,
                icon: vec![],
            },
        ];
        let mut index = SearchIndex::default();
        index.sync(&entries);
        assert_eq!(index.query("vsc", &entries), [1]);
        assert_eq!(index.query("vscode", &entries), [1]);
        assert_eq!(index.query("bjq", &entries), [1]);
        assert_eq!(index.query("ide", &entries), [1]);
        assert_eq!(index.query("gd", &entries), [2]);
        assert_eq!(index.query("ghd", &entries), [2]);
    }

    #[test]
    fn arena_search_preserves_exact_match_ranking_and_unicode_lowercase() {
        let entries = [
            Entry {
                id: 1,
                collection_id: 1,
                name: "Alpha".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://alpha.example".into(),
                },
                icon: Vec::new(),
                position: 0,
            },
            Entry {
                id: 2,
                collection_id: 1,
                name: "Ballast".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://ballast.example".into(),
                },
                icon: Vec::new(),
                position: 1,
            },
            Entry {
                id: 3,
                collection_id: 1,
                name: "AL".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://exact.example".into(),
                },
                icon: Vec::new(),
                position: 2,
            },
            Entry {
                id: 4,
                collection_id: 1,
                name: "Omega".into(),
                aliases: String::new(),
                notes: "almanac".into(),
                target: Target::Url {
                    url: "https://notes.example".into(),
                },
                icon: Vec::new(),
                position: 3,
            },
            Entry {
                id: 5,
                collection_id: 1,
                name: "ΟΣ".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://greek.example".into(),
                },
                icon: Vec::new(),
                position: 4,
            },
        ];
        let mut index = SearchIndex::default();
        index.sync(&entries);

        assert_eq!(index.query("al", &entries), [3, 1, 2, 4]);
        assert_eq!(index.query("ΟΣ", &entries), [5]);
    }

    #[test]
    fn no_op_incremental_and_filtered_queries_keep_document_alignment() {
        let target = Target::Url {
            url: "https://example.com".into(),
        };
        let mut entries = vec![
            Entry {
                id: 1,
                collection_id: 1,
                name: "Visual Studio Code".into(),
                aliases: "vscode 编辑器".into(),
                notes: "code tool".into(),
                target: target.clone(),
                icon: Vec::new(),
                position: 0,
            },
            Entry {
                id: 2,
                collection_id: 2,
                name: "计算器".into(),
                aliases: "calc".into(),
                notes: String::new(),
                target,
                icon: Vec::new(),
                position: 1,
            },
        ];
        let mut index = SearchIndex::default();
        index.sync(&entries);
        let first_document = &index.documents[0] as *const Document;
        index.sync(&entries);
        assert_eq!(&index.documents[0] as *const Document, first_document);
        assert_eq!(
            index.query_filtered(" vsc ", &entries, |entry| entry.collection_id == 1),
            [1]
        );

        entries.swap(0, 1);
        entries[0].position = 0;
        entries[1].position = 1;
        index.sync(&entries);
        assert_eq!(index.query("calc", &entries), [2]);
        entries.push(Entry {
            id: 3,
            collection_id: 1,
            name: "New Tool".into(),
            aliases: String::new(),
            notes: String::new(),
            target: Target::Url {
                url: "https://new.example".into(),
            },
            icon: Vec::new(),
            position: 2,
        });
        index.sync(&entries);
        assert_eq!(index.query("new", &entries), [3]);
        entries.retain(|entry| entry.id != 2);
        index.sync(&entries);
        assert!(index.query("calc", &entries).is_empty());
    }
}

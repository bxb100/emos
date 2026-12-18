use std::borrow::Cow;
use std::collections::HashMap;

use anyhow::Context;
use anyhow::Result;
use foldhash::fast::RandomState;
use serde::Serialize;
use serde::de::DeserializeOwned;

pub(crate) type CacheMap = HashMap<String, Box<[u8]>, RandomState>;

const MAGIC: [u8; 8] = *b"EMOSC\x01\x00\x00";
const FLAG_LZ4: u8 = 1;
const HEADER_LEN: usize = 20;
const LZ4_MIN_BYTES: usize = 64;
const MAX_PAYLOAD_BYTES: usize = 256 * 1024 * 1024;
const ENTRY_HEADER_LEN: usize = 8;

const CRC32_TABLE: [u32; 256] = build_crc32_table();

const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}

pub(crate) fn encode_value<V: Serialize>(value: &V) -> Result<Vec<u8>> {
    Ok(postcard::to_allocvec(value)?)
}

pub(crate) fn decode_value<V: DeserializeOwned>(bytes: &[u8]) -> Result<V> {
    Ok(postcard::from_bytes(bytes)?)
}

pub(crate) fn encode_snapshot(map: &CacheMap) -> Result<Vec<u8>> {
    let mut entries: Vec<(&str, &[u8])> =
        map.iter().map(|(k, v)| (k.as_str(), v.as_ref())).collect();
    // Sorting guarantees deterministic snapshots and improves LZ4 prefix matching.
    entries.sort_unstable_by_key(|(k, _)| *k);

    let entry_count = u32::try_from(entries.len()).context("cache entry count exceeds u32")?;
    let mut raw_len: usize = 4;
    for &(k, v) in &entries {
        let _ = u32::try_from(k.len()).context("cache key length exceeds u32")?;
        let _ = u32::try_from(v.len()).context("cache value length exceeds u32")?;
        raw_len = raw_len
            .checked_add(ENTRY_HEADER_LEN)
            .and_then(|n| n.checked_add(k.len()))
            .and_then(|n| n.checked_add(v.len()))
            .context("cache snapshot size overflow")?;
    }
    let raw_len_u32 = u32::try_from(raw_len).context("cache snapshot size exceeds u32")?;
    anyhow::ensure!(
        raw_len <= MAX_PAYLOAD_BYTES,
        "cache snapshot exceeds max payload size ({raw_len} > {MAX_PAYLOAD_BYTES})"
    );

    let mut raw = Vec::with_capacity(raw_len);
    raw.extend_from_slice(&entry_count.to_le_bytes());
    for (k, v) in entries {
        raw.extend_from_slice(&(k.len() as u32).to_le_bytes());
        raw.extend_from_slice(&(v.len() as u32).to_le_bytes());
        raw.extend_from_slice(k.as_bytes());
        raw.extend_from_slice(v);
    }

    let checksum = crc32(&raw);
    let compressed = (raw.len() >= LZ4_MIN_BYTES)
        .then(|| lz4_flex::block::compress(&raw))
        .filter(|c| c.len() < raw.len());

    let (flags, payload): (u8, &[u8]) = match compressed.as_deref() {
        Some(c) => (FLAG_LZ4, c),
        None => (0, &raw),
    };

    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(&MAGIC);
    out.push(flags);
    out.extend_from_slice(&[0u8; 3]);
    out.extend_from_slice(&raw_len_u32.to_le_bytes());
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

pub(crate) fn decode_snapshot(bytes: &[u8]) -> Result<CacheMap> {
    anyhow::ensure!(
        bytes.len() >= HEADER_LEN,
        "cache snapshot truncated ({} bytes)",
        bytes.len()
    );
    anyhow::ensure!(bytes[..8] == MAGIC, "invalid cache snapshot magic");
    let flags = bytes[8];
    anyhow::ensure!(
        bytes[9..12] == [0, 0, 0],
        "non-zero reserved header bytes in cache snapshot"
    );
    anyhow::ensure!(
        flags & !FLAG_LZ4 == 0,
        "unsupported flags in cache snapshot: {flags:#x}"
    );

    let uncompressed_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let expected_crc = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    anyhow::ensure!(
        uncompressed_len <= MAX_PAYLOAD_BYTES,
        "cache snapshot uncompressed size exceeds limit: {uncompressed_len}"
    );

    let payload = &bytes[HEADER_LEN..];
    let raw: Cow<'_, [u8]> = if flags & FLAG_LZ4 != 0 {
        let decompressed = lz4_flex::block::decompress(payload, uncompressed_len)
            .context("LZ4 decompression failed")?;
        anyhow::ensure!(
            decompressed.len() == uncompressed_len,
            "decompressed length mismatch: expected {uncompressed_len}, got {}",
            decompressed.len()
        );
        Cow::Owned(decompressed)
    } else {
        anyhow::ensure!(
            payload.len() == uncompressed_len,
            "raw payload length mismatch: expected {uncompressed_len}, got {}",
            payload.len()
        );
        Cow::Borrowed(payload)
    };

    anyhow::ensure!(
        crc32(&raw) == expected_crc,
        "cache snapshot checksum mismatch"
    );

    let mut cursor = 0usize;
    let entry_count = read_u32(&raw, &mut cursor)? as usize;
    let min_bytes = entry_count
        .checked_mul(ENTRY_HEADER_LEN)
        .context("cache entry count overflow")?;
    anyhow::ensure!(
        raw.len().saturating_sub(cursor) >= min_bytes,
        "cache snapshot entry count exceeds remaining payload"
    );

    let mut map = HashMap::with_capacity_and_hasher(entry_count, RandomState::default());
    for _ in 0..entry_count {
        let key_len = read_u32(&raw, &mut cursor)? as usize;
        let val_len = read_u32(&raw, &mut cursor)? as usize;
        let key_bytes = read_slice(&raw, &mut cursor, key_len)?;
        let key = std::str::from_utf8(key_bytes).context("invalid UTF-8 cache key")?;
        let val_bytes = read_slice(&raw, &mut cursor, val_len)?;
        map.insert(key.to_owned(), Box::from(val_bytes));
    }

    anyhow::ensure!(
        cursor == raw.len(),
        "unexpected trailing bytes in cache snapshot"
    );
    Ok(map)
}

fn read_u32(buf: &[u8], cursor: &mut usize) -> Result<u32> {
    let slice = read_slice(buf, cursor, 4)?;
    Ok(u32::from_le_bytes(slice.try_into().unwrap()))
}

fn read_slice<'a>(buf: &'a [u8], cursor: &mut usize, len: usize) -> Result<&'a [u8]> {
    let end = cursor
        .checked_add(len)
        .filter(|&end| end <= buf.len())
        .context("unexpected end of cache snapshot")?;
    let slice = &buf[*cursor..end];
    *cursor = end;
    Ok(slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_map() -> CacheMap {
        HashMap::with_hasher(RandomState::default())
    }

    #[test]
    fn empty_snapshot_round_trip() {
        let map = new_map();
        let encoded = encode_snapshot(&map).unwrap();
        assert_eq!(encoded.len(), HEADER_LEN + 4);
        assert_eq!(encoded[8], 0);
        let decoded = decode_snapshot(&encoded).unwrap();
        assert!(decoded.is_empty());
    }

    #[test]
    fn small_raw_snapshot_round_trip() {
        let mut map = new_map();
        let val = encode_value(&"hello".to_string()).unwrap();
        map.insert("k".to_string(), val.into_boxed_slice());

        let encoded = encode_snapshot(&map).unwrap();
        assert_eq!(encoded[8], 0);
        let decoded = decode_snapshot(&encoded).unwrap();
        assert_eq!(decoded.len(), 1);
        let got: String = decode_value(&decoded["k"]).unwrap();
        assert_eq!(got, "hello");
    }

    #[test]
    fn large_lz4_snapshot_round_trip_and_determinism() {
        let mut map_a = new_map();
        let mut map_b = new_map();
        for i in 0..200u32 {
            let k = format!("douban_video_air_date_v2_{i:04}");
            let v = encode_value(&(i, "title_prefix_repeated_content".to_string())).unwrap();
            map_a.insert(k, v.into_boxed_slice());
        }
        for i in (0..200u32).rev() {
            let k = format!("douban_video_air_date_v2_{i:04}");
            let v = encode_value(&(i, "title_prefix_repeated_content".to_string())).unwrap();
            map_b.insert(k, v.into_boxed_slice());
        }

        let enc_a = encode_snapshot(&map_a).unwrap();
        let enc_b = encode_snapshot(&map_b).unwrap();
        assert_eq!(enc_a, enc_b);
        assert_eq!(enc_a[8], FLAG_LZ4);

        let decoded = decode_snapshot(&enc_a).unwrap();
        assert_eq!(decoded.len(), 200);
        let got: (u32, String) = decode_value(&decoded["douban_video_air_date_v2_0042"]).unwrap();
        assert_eq!(got, (42, "title_prefix_repeated_content".to_string()));
    }

    #[test]
    fn rejects_corrupt_header_checksum_truncation_and_trailing_bytes() {
        let mut map = new_map();
        for i in 0..20u32 {
            let k = format!("key_{i}");
            let v = encode_value(&format!("repeated_value_payload_{i}")).unwrap();
            map.insert(k, v.into_boxed_slice());
        }
        let encoded = encode_snapshot(&map).unwrap();

        let mut bad_magic = encoded.clone();
        bad_magic[0] = b'X';
        assert!(decode_snapshot(&bad_magic).is_err());

        let mut bad_reserved = encoded.clone();
        bad_reserved[9] = 1;
        assert!(decode_snapshot(&bad_reserved).is_err());

        let mut bad_flags = encoded.clone();
        bad_flags[8] = 0x80;
        assert!(decode_snapshot(&bad_flags).is_err());

        let mut bad_crc = encoded.clone();
        let last = bad_crc.len() - 1;
        bad_crc[last] ^= 0xFF;
        assert!(decode_snapshot(&bad_crc).is_err());

        assert!(decode_snapshot(&encoded[..HEADER_LEN - 1]).is_err());
        assert!(decode_snapshot(&encoded[..encoded.len() - 1]).is_err());

        let mut raw_map = new_map();
        raw_map.insert(
            "a".to_string(),
            encode_value(&1u8).unwrap().into_boxed_slice(),
        );
        let mut raw_encoded = encode_snapshot(&raw_map).unwrap();
        raw_encoded.push(0xAA);
        assert!(decode_snapshot(&raw_encoded).is_err());
    }
}

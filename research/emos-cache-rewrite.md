# `emos-cache` Rewrite: Replacing Per-Entry Brotli + MessagePack with Postcard + Whole-Snapshot LZ4

## Root-Cause Diagnosis of the Legacy Implementation

Profiling and inspecting the original `crates/emos-cache/src/file.rs` alongside `data/cache/simple_cache.mpbr` (2,303 entries, 344,483 bytes) identified four compounding bottlenecks:

1. **Per-entry Brotli compression (`quality = 7`, `lgwin = 18`, 64 KiB buffer)**: Every `set` allocated a fresh `brotli::CompressorWriter` with a 64 KiB buffer and `lgwin = 18` state tables to compress ~80–120 byte values individually. Every `get` instantiated a fresh `brotli::Decompressor`. Compressing tiny payloads one-by-one prevents cross-entry dictionary sharing and dominates CPU time (`222.331 ms` for 2,303 `set` calls).
2. **`Box<[u8]>` serialized as a MessagePack integer array (`0xdc`)**: In `EncodedEntry`, `compressed: Box<[u8]>` lacked `serde_bytes`, so `rmp_serde` encoded bytes >= `0x80` as 2-byte MessagePack `uint8` (`0xcc <byte>`) elements inside a `0xdc` array. Across 2,303 entries, 184,488 bytes of raw Brotli output expanded to 247,979 bytes (+34.4% bloat) before adding keys and outer map framing (`344,483` bytes total).
3. **`rmp_serde::encode::write_named` field-name repetition**: Every entry repeated all struct field names in every serialized value.
4. **Misaligned map & lock primitives**: `BTreeMap<String, EncodedEntry>` caused pointer chasing and `O(log N)` string comparisons per lookup, while `tokio::sync::RwLock` forced async overhead on CPU-bound in-memory map operations and risked blocking Tokio worker threads during Brotli/MessagePack decoding.

## Architecture: Before vs. After

```mermaid
flowchart LR
    subgraph Before["Legacy FileCache (.mpbr)"]
        B1["set(k, v).await"] --> B2["rmp_serde::write_named"]
        B2 --> B3["Per-entry Brotli q=7 lgwin=18"]
        B3 --> B4["tokio::sync::RwLock + BTreeMap"]
        B4 --> B5["rmp_serde map w/ 0xdc byte arrays"]
    end

    subgraph After["New FileCache (.ecache)"]
        A1["set(k, v)"] --> A2["postcard::to_allocvec (no lock)"]
        A2 --> A3["parking_lot::RwLock + foldhash HashMap"]
        A3 --> A4["Sorted table + IEEE CRC32 + Whole-file LZ4"]
        A4 --> A5["NamedTempFile::persist + FileStamp check"]
    end
```

### Key Design Choices

- **Runtime-agnostic synchronous core (`parking_lot::RwLock` + `foldhash`)**: Eliminates Tokio dependency from `emos-cache` while providing fast uncontended locking (`get` and `set` encode/decode outside or under minimal critical sections; `set` serializes before acquiring the write lock).
- **`postcard` per-entry encoding**: Positional, compact varint binary encoding with zero field-name overhead and fast deserialization.
- **Whole-snapshot LZ4 compression (`lz4_flex`, pure safe Rust)**: Compressing the sorted `(key, value)` table as a single block exploits shared key prefixes (`douban_video_*`) and repeated strings across entries while keeping compression/decompression overhead in the sub-millisecond range. Payloads smaller than 64 bytes (or incompressible payloads) are stored uncompressed.
- **Stronger external-write detection (`FileStamp`)**: Replaces raw file-length comparison with `(len, modified, unix::ino)`, catching equal-size external overwrites before atomic rename.

## `.ecache` v1 Binary Wire Format

All integers are little-endian.

| Offset | Size | Field | Description |
| -- | -- | -- | -- |
| `0` | `8` | `magic` | `EMOSC\x01\x00\x00` |
| `8` | `1` | `flags` | Bit `0` (`0x01`): `FLAG_LZ4`; bits `1..7` must be `0` |
| `9` | `3` | `reserved` | Must be `[0, 0, 0]` |
| `12` | `4` | `uncompressed_len` | `u32` byte length of uncompressed table (`<= 256 MiB`) |
| `16` | `4` | `crc32` | IEEE 802.3 CRC32 (`0xEDB88320`) over uncompressed table |
| `20` | `N` | `payload` | Raw table (`flags == 0`) or LZ4 block (`flags == 1`) |

Uncompressed table layout:

1. `entry_count: u32` (sorted lexicographically by UTF-8 key for deterministic snapshots and maximal LZ4 prefix sharing)
2. Repeated `entry_count` times: `key_len: u32` | `val_len: u32` | `key_utf8: [u8; key_len]` | `val_postcard: [u8; val_len]`

## Measured `--release` Benchmark & File Size Impact

Benchmarked on the real 2,303-entry `simple_cache` dataset (`Vec<WatchlistVideo>` values) in `--release` mode on macOS (median across 5 iterations for legacy, 20 iterations for new; `get` measured over 100 hot passes for new):

| Metric | Legacy (`.mpbr`) | New (`.ecache`) | Improvement |
| -- | -- | -- | -- |
| `set` (2,303 entries) | `222.331 ms` | `0.753 ms` | **295.3x faster** |
| `get` (2,303 hot reads) | `8.216 ms` | `0.388 ms` | **21.2x faster** |
| `load` (cold open + first `get`) | `4.539 ms` | `0.956 ms` | **4.7x faster** |
| `save` (atomic temp file + rename) | `3.466 ms` | `1.947 ms` | **1.8x faster** |
| `simple_cache` disk size | `344,483 B` | `108,377 B` | **68.54% smaller** |
| `trakt_auth` disk size | `385 B` | `278 B` | **27.79% smaller** |

### Why `get` and `save` Scale Differently from `set`

- **`get` (`0.388 ms` / 2,303 entries ≈ `168 ns/entry`)**: `get` returns owned `V` (`Vec<WatchlistVideo>` containing heap-allocated `String` titles and dates) without requiring `V: Clone` or an `Arc<V>` decoded cache. Deserializing and heap-allocating 2,303 vectors and strings sets the physical floor at ~168 ns per call.
- **`save` (`1.947 ms`)**: Snapshot encoding + LZ4 compression takes fractions of a millisecond; the majority of `1.947 ms` is macOS APFS filesystem syscall overhead for `NamedTempFile` creation, write, and `rename` (`persist`).

## Dependency Impact

`brotli`, `brotli-decompressor`, `rmp-serde`, `rmp`, and `tokio` were removed from `crates/emos-cache` (`brotli` and `rmp-serde` were eliminated from the entire workspace dependency tree).

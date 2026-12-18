# emos-cache

`FileCache<V>` stores a map with string keys in a local `.ecache` file. Values are
serialized with `postcard`, indexed in memory via `foldhash` under a `parking_lot::RwLock`,
and persisted atomically as deterministic, IEEE CRC32-checked, whole-snapshot LZ4-compressed
binary files.

## Public API

Import `use emos_cache::FileCache;` and call:

- `FileCache::new(path)` — prepares a lazy cache handle targeting `<path>.ecache`
- `path(&self)` — returns the resolved `.ecache` path
- `get(&self, key)` — lazily loads the snapshot on first access and decodes the entry
- `set(&self, key, value)` — encodes the value and updates the in-memory map if changed
- `delete(&self, key)` — removes an entry if present
- `save(&self)` — atomically writes pending changes and reports external-write conflicts

`Drop` performs a best-effort synchronous `save` if pending changes remain. External
writes are detected before atomic rename by comparing file length, modification time,
and (on Unix) inode number against the last observed state.

use std::borrow::Borrow;
use std::collections::hash_map::Entry;
use std::fs;
use std::fs::File;
use std::io;
use std::io::Read;
use std::io::Write;
use std::marker::PhantomData;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;

use anyhow::Result;
use parking_lot::RwLock;
use parking_lot::RwLockWriteGuard;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tempfile::NamedTempFile;
use tracing::debug;
use tracing::error;

use crate::codec;
use crate::codec::CacheMap;

const CACHE_EXTENSION: &str = "ecache";

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    ino: u64,
}

impl FileStamp {
    fn from_metadata(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            ino: meta.ino(),
        }
    }

    fn from_path(path: &Path) -> io::Result<Option<Self>> {
        match fs::metadata(path) {
            Ok(meta) => Ok(Some(Self::from_metadata(&meta))),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }
}

struct CacheState {
    data: Option<CacheMap>,
    dirty: bool,
    expected_stamp: Option<FileStamp>,
}

/// File-backed KV cache storing postcard-encoded values in a single LZ4-compressed
/// `.ecache` snapshot. Existing files load lazily on first access; `save` persists
/// pending edits atomically, and `Drop` performs a best-effort save.
pub struct FileCache<V> {
    path: PathBuf,
    state: RwLock<CacheState>,
    _value: PhantomData<fn() -> V>,
}

impl<V> FileCache<V> {
    pub fn new(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().with_extension(CACHE_EXTENSION);
        // Existing files stay unloaded until first get/set/delete.
        let data = if path.exists() {
            None
        } else {
            Some(CacheMap::default())
        };

        Self {
            path,
            state: RwLock::new(CacheState {
                data,
                dirty: false,
                expected_stamp: None,
            }),
            _value: PhantomData,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl<V: Serialize + DeserializeOwned> FileCache<V> {
    #[inline]
    pub fn get(&self, key: &str) -> Result<Option<V>> {
        let guard = {
            let read = self.state.read();
            if read.data.is_some() {
                read
            } else {
                drop(read);
                RwLockWriteGuard::downgrade(self.lock_for_write()?)
            }
        };

        let Some(raw_bytes) = guard.data.as_ref().unwrap().get(key) else {
            return Ok(None);
        };

        match codec::decode_value(raw_bytes) {
            Ok(val) => Ok(Some(val)),
            Err(err) => {
                error!(
                    "Decoding cache value for {:?} failed in {} {err}",
                    key,
                    self.path.display()
                );
                drop(guard);
                let _ = self.delete(key);
                Err(err)
            }
        }
    }

    #[inline]
    pub fn set(&self, key: impl Into<String>, value: impl Borrow<V>) -> Result<()> {
        let encoded = codec::encode_value(value.borrow())?;
        let mut state = self.lock_for_write()?;
        let map = state.data.as_mut().unwrap();
        match map.entry(key.into()) {
            Entry::Occupied(e) if e.get().as_ref() == encoded.as_slice() => {}
            Entry::Occupied(mut e) => {
                e.insert(encoded.into_boxed_slice());
                state.dirty = true;
            }
            Entry::Vacant(e) => {
                e.insert(encoded.into_boxed_slice());
                state.dirty = true;
            }
        }
        Ok(())
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        let mut state = self.lock_for_write()?;
        if state.data.as_mut().unwrap().remove(key).is_some() {
            state.dirty = true;
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        let mut state = self.state.write();
        Self::save_state(&mut state, &self.path)
    }

    fn lock_for_write(&self) -> Result<RwLockWriteGuard<'_, CacheState>> {
        let mut state = self.state.write();
        if state.data.is_none() {
            let (stamp, map) = Self::load_from_disk(&self.path)?;
            state.expected_stamp = Some(stamp);
            state.data = Some(map);
        }
        Ok(state)
    }

    fn load_from_disk(path: &Path) -> Result<(FileStamp, CacheMap)> {
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        let stamp = FileStamp::from_metadata(&meta);
        let mut buf = Vec::with_capacity(meta.len() as usize);
        file.read_to_end(&mut buf)?;
        let map = codec::decode_snapshot(&buf)?;
        Ok((stamp, map))
    }
}

impl<V> FileCache<V> {
    fn save_state(state: &mut CacheState, path: &Path) -> Result<()> {
        if !state.dirty {
            return Ok(());
        }

        let map = state.data.as_ref().unwrap();
        debug!("saving {} {} rows", path.display(), map.len());

        let snapshot = codec::encode_snapshot(map)?;
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => {
                fs::create_dir_all(p)?;
                p
            }
            _ => Path::new("."),
        };

        let mut tmp = NamedTempFile::new_in(parent)?;
        tmp.write_all(&snapshot)?;
        tmp.flush()?;

        // Checked right before rename to minimize the external-write race window.
        let current_stamp = FileStamp::from_path(path)?;
        anyhow::ensure!(
            current_stamp == state.expected_stamp,
            "Cache file changed while saving {}",
            path.display()
        );

        let persisted = tmp.persist(path).map_err(|e| e.error)?;
        state.expected_stamp = Some(FileStamp::from_metadata(&persisted.metadata()?));
        state.dirty = false;
        Ok(())
    }
}

impl<V> Drop for FileCache<V> {
    fn drop(&mut self) {
        let state = self.state.get_mut();
        if state.dirty
            && let Err(err) = Self::save_state(state, &self.path)
        {
            error!("Cache file save failed: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[test]
    fn empty_save_leaves_cache_usable() {
        let directory = tempfile::tempdir().unwrap();
        let cache = FileCache::<String>::new(directory.path().join("cache.bin"));

        cache.save().unwrap();
        assert_eq!(cache.get("missing").unwrap(), None);
        cache.set("token", "value".to_string()).unwrap();
        assert_eq!(cache.get("token").unwrap().as_deref(), Some("value"));
    }

    #[test]
    fn save_then_update_persists_latest_value() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.bin");
        let cache = FileCache::<String>::new(&path);
        cache.set("token", "first".to_string()).unwrap();
        cache.save().unwrap();
        cache.set("token", "updated value".to_string()).unwrap();
        cache.save().unwrap();
        assert_eq!(
            cache.get("token").unwrap().as_deref(),
            Some("updated value")
        );

        let reopened = FileCache::<String>::new(&path);
        assert_eq!(
            reopened.get("token").unwrap().as_deref(),
            Some("updated value")
        );
    }

    #[test]
    fn set_same_value_does_not_mark_dirty() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.bin");
        let cache = FileCache::<String>::new(&path);
        cache.set("token", "same".to_string()).unwrap();
        cache.save().unwrap();

        cache.set("token", "same".to_string()).unwrap();
        assert!(!cache.state.read().dirty);
    }

    #[test]
    fn set_save_and_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("oauth_token.bin");
        let cache = FileCache::<String>::new(&path);
        cache.set("hello", "world".to_string()).unwrap();
        cache.save().unwrap();

        assert_eq!(cache.get("hello").unwrap().as_deref(), Some("world"));
        drop(cache);

        let cache = FileCache::<String>::new(&path);
        assert_eq!(cache.get("hello").unwrap().as_deref(), Some("world"));
    }

    #[test]
    fn delete_save_and_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("oauth_token.bin");
        let cache = FileCache::<String>::new(&path);
        cache.set("hello", "world".to_string()).unwrap();
        cache.save().unwrap();
        cache.delete("hello").unwrap();
        cache.save().unwrap();
        drop(cache);

        let cache = FileCache::<String>::new(&path);
        assert_eq!(cache.get("hello").unwrap(), None);
    }

    #[test]
    fn reopen_without_explicit_save() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.bin");
        let cache = FileCache::<(String, String)>::new(&path);
        cache
            .set("hello", ("world".to_string(), "etc".to_string()))
            .unwrap();
        let res = cache.get("hello").unwrap().unwrap();
        drop(cache);
        assert_eq!(res, ("world".to_string(), "etc".to_string()));

        let cache = FileCache::<(String, String)>::new(&path);
        let res2 = cache.get("hello").unwrap().unwrap();
        assert_eq!(res2, ("world".to_string(), "etc".to_string()));
    }

    #[test]
    fn mixed_value_schemas_coexist_in_one_file() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct OtherSchema {
            flag: bool,
            items: Vec<u32>,
        }

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("shared");

        let first = FileCache::<OtherSchema>::new(&path);
        first
            .set(
                "other_key",
                OtherSchema {
                    flag: true,
                    items: vec![1, 2, 3],
                },
            )
            .unwrap();
        first.save().unwrap();
        drop(first);

        let second = FileCache::<String>::new(&path);
        second.set("str_key", "value".to_string()).unwrap();
        second.save().unwrap();
        drop(second);

        let first_reopened = FileCache::<OtherSchema>::new(&path);
        assert_eq!(
            first_reopened.get("other_key").unwrap(),
            Some(OtherSchema {
                flag: true,
                items: vec![1, 2, 3]
            })
        );
        let second_reopened = FileCache::<String>::new(&path);
        assert_eq!(
            second_reopened.get("str_key").unwrap().as_deref(),
            Some("value")
        );
    }

    #[test]
    fn corrupt_value_evicts_only_bad_key() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("corrupt");

        let writer = FileCache::<u8>::new(&path);
        writer.set("bad", 1u8).unwrap();
        writer.save().unwrap();
        drop(writer);

        let reader = FileCache::<String>::new(&path);
        reader.set("good", "ok".to_string()).unwrap();
        assert!(reader.get("bad").is_err());
        assert_eq!(reader.get("bad").unwrap(), None);
        assert_eq!(reader.get("good").unwrap().as_deref(), Some("ok"));
        reader.save().unwrap();
    }

    #[test]
    fn explicit_save_reports_external_write_race() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.bin");
        let first = FileCache::<String>::new(&path);
        let second = FileCache::<String>::new(&path);

        first.set("token", "first".to_string()).unwrap();
        second.set("token", "second".to_string()).unwrap();
        first.save().unwrap();

        let error = second.save().unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Cache file changed while saving")
        );

        // Avoid retrying the deliberately stale write in Drop.
        second.state.write().dirty = false;
        let reopened = FileCache::<String>::new(&path);
        assert_eq!(reopened.get("token").unwrap().as_deref(), Some("first"));
    }

    #[test]
    fn explicit_save_detects_equal_size_external_overwrite() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("equal_size");
        let seed = FileCache::<String>::new(&path);
        seed.set("token", "aaaa".to_string()).unwrap();
        seed.save().unwrap();
        drop(seed);

        let first = FileCache::<String>::new(&path);
        let second = FileCache::<String>::new(&path);
        assert_eq!(first.get("token").unwrap().as_deref(), Some("aaaa"));
        assert_eq!(second.get("token").unwrap().as_deref(), Some("aaaa"));

        first.set("token", "bbbb".to_string()).unwrap();
        first.save().unwrap();

        second.set("token", "cccc".to_string()).unwrap();
        let error = second.save().unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Cache file changed while saving")
        );

        second.state.write().dirty = false;
        let reopened = FileCache::<String>::new(&path);
        assert_eq!(reopened.get("token").unwrap().as_deref(), Some("bbbb"));
    }

    #[test]
    fn concurrent_reads_after_lazy_load() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("concurrent");
        let seed = FileCache::<u32>::new(&path);
        for i in 0..100u32 {
            seed.set(format!("k_{i}"), i).unwrap();
        }
        seed.save().unwrap();
        drop(seed);

        let cache = FileCache::<u32>::new(&path);
        std::thread::scope(|s| {
            for t in 0..4u32 {
                let cache = &cache;
                s.spawn(move || {
                    for i in 0..100u32 {
                        let idx = (i + t * 17) % 100;
                        assert_eq!(cache.get(&format!("k_{idx}")).unwrap(), Some(idx));
                    }
                });
            }
        });
    }
}

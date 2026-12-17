use crate::FileAccess;
use std::{
    cell::RefCell,
    collections::VecDeque,
    io::{self, Cursor, Read},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Default)]
/// Snapshot of cache hits, misses, entry count and cached file body bytes.
pub struct CacheStatistics {
    /// Lookups served from the cache.
    pub hits: usize,
    /// Lookups that did not find a cached entry.
    pub misses: usize,
    /// Number of entries currently retained.
    pub entries: usize,
    /// Cached file body bytes. Keys, listings and existence checks are uncharged.
    pub bytes: usize,
}

#[derive(Clone)]
enum Value {
    Exists(bool),
    Listing(Vec<String>),
    Body(Arc<[u8]>),
}
impl Value {
    fn bytes(&self) -> usize {
        if let Self::Body(data) = self {
            data.len()
        } else {
            0
        }
    }
}

struct Cache {
    entries: VecDeque<(String, Value)>,
    limit: usize,
    budget: usize,
    stats: CacheStatistics,
}

impl Cache {
    fn get(&mut self, key: &str) -> Option<Value> {
        if let Some(i) = self.entries.iter().position(|(k, _)| k == key) {
            let entry = self.entries.remove(i).unwrap();
            let value = entry.1.clone();
            self.entries.push_back(entry);
            self.stats.hits += 1;
            Some(value)
        } else {
            self.stats.misses += 1;
            None
        }
    }
    fn put(&mut self, key: String, value: Value) {
        self.stats.bytes += value.bytes();
        self.entries.push_back((key, value));
        while self.entries.len() > self.limit || self.stats.bytes > self.budget {
            self.stats.bytes -= self.entries.pop_front().unwrap().1.bytes();
        }
        self.stats.entries = self.entries.len();
    }
}

struct Recording<'a> {
    reader: Box<dyn Read + 'a>,
    cache: &'a mut Cache,
    pending: Option<(String, Vec<u8>)>,
}

impl Read for Recording<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = self.reader.read(buf).inspect_err(|_| self.pending = None)?;
        if n == 0 {
            if let Some((key, bytes)) = self.pending.take() {
                self.cache.put(key, Value::Body(bytes.into()));
            }
        } else if let Some((_, bytes)) = &mut self.pending {
            if n > self.cache.budget - bytes.len() {
                self.pending = None
            } else {
                bytes.extend_from_slice(&buf[..n])
            }
        }
        Ok(n)
    }
}

/// Bounded cache borrowing one package. Only reads completed through EOF are stored.
pub struct CachedFileAccess<'a> {
    source: &'a mut dyn FileAccess,
    cache: RefCell<Cache>,
}

impl<'a> CachedFileAccess<'a> {
    /// Wrap a provider with up to 128 entries and 16 MiB of cached file bodies.
    pub fn new(source: &'a mut dyn FileAccess) -> Self {
        Self::with_limits(source, 128, 16 << 20)
    }
    /// Wrap a provider with an entry limit and a byte budget for file bodies only.
    pub fn with_limits(
        source: &'a mut dyn FileAccess,
        max_entries: usize,
        max_bytes: usize,
    ) -> Self {
        assert!(max_entries > 0, "max_entries must be positive");
        Self {
            source,
            cache: RefCell::new(Cache {
                entries: VecDeque::new(),
                limit: max_entries,
                budget: max_bytes,
                stats: CacheStatistics::default(),
            }),
        }
    }
    /// Snapshot of cache hits, misses, entry count and cached file body bytes.
    pub fn statistics(&self) -> CacheStatistics {
        self.cache.borrow().stats
    }
}

impl FileAccess for CachedFileAccess<'_> {
    fn root(&self) -> &str {
        self.source.root()
    }
    fn total_size(&self) -> Option<u64> {
        self.source.total_size()
    }
    fn prefetch_common_files(&mut self) {
        self.source.prefetch_common_files()
    }
    fn clear_caches(&mut self) {
        let cache = self.cache.get_mut();
        cache.entries.clear();
        cache.stats.entries = 0;
        cache.stats.bytes = 0;
        self.source.clear_caches();
    }
    fn file_exists(&self, path: &str) -> io::Result<bool> {
        let key = format!("exists:{path}");
        if let Some(Value::Exists(value)) = self.cache.borrow_mut().get(&key) {
            return Ok(value);
        }
        let exists = self.source.file_exists(path)?;
        self.cache.borrow_mut().put(key, Value::Exists(exists));
        Ok(exists)
    }
    fn list_files(&self, dir: &str) -> io::Result<Vec<String>> {
        let key = format!("list:{dir}");
        if let Some(Value::Listing(names)) = self.cache.borrow_mut().get(&key) {
            return Ok(names);
        }
        let names = self.source.list_files(dir)?;
        self.cache
            .borrow_mut()
            .put(key, Value::Listing(names.clone()));
        Ok(names)
    }
    fn open(&mut self, path: &str) -> io::Result<Box<dyn Read + '_>> {
        let key = format!("body:{path}");
        let cache = self.cache.get_mut();
        if let Some(Value::Body(data)) = cache.get(&key) {
            return Ok(Box::new(Cursor::new(data)));
        }
        Ok(Box::new(Recording {
            reader: self.source.open(path)?,
            cache,
            pending: Some((key, Vec::new())),
        }))
    }
}

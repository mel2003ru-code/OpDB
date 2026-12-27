//! Experimental B-tree root publication. This is not a recovered B-tree.
//! Only the manifest is replaced; published page bytes are append-only.
//! Durable rename and directory syncing are supported here only on Unix.

use crate::btree_disk::{self, DiskPage, PageStore, PageStoreError};
use crate::btree_lock::OwnedLock;
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAGIC: &[u8; 8] = b"OPDBRM0\0";
const VERSION: u32 = 0;
const LEN: usize = 32;
static TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

#[cfg(all(test, unix))]
#[path = "../tests/support/task_089_manifest_lock_drop.rs"]
mod lock_drop_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootManifest {
    pub generation: u64,
    pub root_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitBoundary {
    PagesWritten,
    DataSynced,
    TempWritten,
    TempSynced,
    Renamed,
    DirectorySynced,
}

#[derive(Debug)]
pub enum ManifestError {
    Io(io::Error),
    Pages(PageStoreError),
    BadLength,
    BadMagic,
    UnsupportedVersion(u32),
    Checksum,
    Malformed,
    UnsupportedPlatform,
    Busy,
    InvalidGraph { page_id: u64, reason: &'static str },
    GenerationExhausted,
    /// No more writes after an uncertain I/O or publication outcome.
    Failed,
}

impl From<io::Error> for ManifestError {
    fn from(e: io::Error) -> Self { Self::Io(e) }
}
impl From<PageStoreError> for ManifestError {
    fn from(e: PageStoreError) -> Self { Self::Pages(e) }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB_88320 } else { crc >> 1 };
        }
    }
    !crc
}

pub fn encode_manifest(manifest: RootManifest) -> Result<[u8; LEN], ManifestError> {
    if manifest.generation == 0 || manifest.root_id == 0 {
        return Err(ManifestError::Malformed);
    }
    let mut bytes = [0u8; LEN];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..12].copy_from_slice(&VERSION.to_le_bytes());
    bytes[12..20].copy_from_slice(&manifest.generation.to_le_bytes());
    bytes[20..28].copy_from_slice(&manifest.root_id.to_le_bytes());
    let crc = crc32(&bytes[..28]);
    bytes[28..32].copy_from_slice(&crc.to_le_bytes());
    Ok(bytes)
}

pub fn decode_manifest(bytes: &[u8]) -> Result<RootManifest, ManifestError> {
    if bytes.len() != LEN { return Err(ManifestError::BadLength); }
    if &bytes[..8] != MAGIC { return Err(ManifestError::BadMagic); }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if version != VERSION { return Err(ManifestError::UnsupportedVersion(version)); }
    let stored = u32::from_le_bytes(bytes[28..32].try_into().unwrap());
    if crc32(&bytes[..28]) != stored { return Err(ManifestError::Checksum); }
    let manifest = RootManifest {
        generation: u64::from_le_bytes(bytes[12..20].try_into().unwrap()),
        root_id: u64::from_le_bytes(bytes[20..28].try_into().unwrap()),
    };
    if manifest.generation == 0 || manifest.root_id == 0 {
        return Err(ManifestError::Malformed);
    }
    Ok(manifest)
}

fn parent(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

// Lock an inode that survives manifest atomic replacement. Locking the
// manifest itself would be wrong because rename swaps the locked inode.
fn lock_manifest(path: &Path) -> Result<OwnedLock, ManifestError> {
    let mut name = path.file_name().ok_or(ManifestError::Malformed)?.to_os_string();
    name.push(".lock");
    let file = OpenOptions::new().read(true).write(true)
        .create(true).open(parent(path).join(name))?;
    match OwnedLock::acquire(file) {
        Ok(lock) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(ManifestError::Busy),
        Err(TryLockError::Error(e)) => Err(ManifestError::Io(e)),
    }
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> Result<(), ManifestError> {
    File::open(path)?.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> Result<(), ManifestError> {
    Err(ManifestError::UnsupportedPlatform)
}

/// Owns the PageStore lock for its entire lifetime. Only one publisher/writer
/// may own the pages file; the manifest must be in the same directory as the
/// pages file. A successful publish acknowledges an EveryBatch transaction.
pub struct RootPublisher {
    pages: PageStore,
    _owner_lock: std::sync::Arc<OwnedLock>,
    manifest_path: PathBuf,
    committed: Option<RootManifest>,
    failed: bool,
}

impl RootPublisher {
    /// Configure the disposable PageStore cache without reviving failed publishers.
    pub fn configure_page_cache(&mut self, policy: crate::btree_disk::CachePolicy, budget_bytes: usize) -> Result<(), ManifestError> {
        if self.failed { return Err(ManifestError::Failed); }
        self.pages.configure_cache(policy, budget_bytes).map_err(ManifestError::Pages)
    }

    pub fn page_cache_stats(&self) -> crate::btree_disk::PageCacheStats {
        self.pages.cache_stats()
    }

    /// Start a new experimental database. Unpublished files cannot be opened
    /// as a committed database until the initial root is published.
    pub fn create(page_path: impl AsRef<Path>, manifest_path: impl AsRef<Path>)
        -> Result<Self, ManifestError>
    {
        if !cfg!(unix) { return Err(ManifestError::UnsupportedPlatform); }
        let page_path = page_path.as_ref();
        let manifest_path = manifest_path.as_ref();
        if page_path == manifest_path || parent(page_path) != parent(manifest_path)
            || manifest_path.file_name().is_none() {
            return Err(ManifestError::Malformed);
        }
        let owner_lock = lock_manifest(manifest_path)?;
        match fs::symlink_metadata(manifest_path) {
            Ok(_) => return Err(ManifestError::Io(io::Error::new(
                io::ErrorKind::AlreadyExists, "manifest exists"
            ))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(ManifestError::Io(e)),
        }
        let pages = PageStore::create(page_path)?;
        Ok(Self { pages, _owner_lock: std::sync::Arc::new(owner_lock), manifest_path: manifest_path.to_path_buf(), committed: None, failed: false })
    }

    /// Reopen only an existing, structurally valid committed root. The
    /// validated reachability traversal also counts stored records, so open
    /// never performs a second full row traversal.
    pub fn open(page_path: impl AsRef<Path>, manifest_path: impl AsRef<Path>)
        -> Result<Self, ManifestError>
    {
        Self::open_with_row_count(page_path, manifest_path).map(|(publisher, _)| publisher)
    }

    /// Same as `open`, additionally returning the committed row count that the
    /// validated traversal observed. No extra page reads are performed.
    pub fn open_with_row_count(
        page_path: impl AsRef<Path>, manifest_path: impl AsRef<Path>,
    ) -> Result<(Self, usize), ManifestError> {
        let page_path = page_path.as_ref();
        let manifest_path = manifest_path.as_ref();
        if page_path == manifest_path || parent(page_path) != parent(manifest_path)
            || manifest_path.file_name().is_none() {
            return Err(ManifestError::Malformed);
        }
        let owner_lock = lock_manifest(manifest_path)?;
        let mut pages = PageStore::open(page_path)?;
        let mut data = Vec::new();
        File::open(manifest_path)?.read_to_end(&mut data)?;
        let manifest = decode_manifest(&data)?;
        let root = pages.read_page(manifest.root_id)?;
        if root.generation != manifest.generation { return Err(ManifestError::Malformed); }
        let (_, rows) = crate::btree_recovery::verify_reachable_with_rows(&mut pages, manifest)?;
        Ok((Self {
            pages, _owner_lock: std::sync::Arc::new(owner_lock), manifest_path: manifest_path.to_path_buf(),
            committed: Some(manifest), failed: false,
        }, rows))
    }

    pub fn root(&self) -> Option<RootManifest> { self.committed }

    pub fn allocate_page_id(&mut self) -> Result<u64, ManifestError> {
        if self.failed { return Err(ManifestError::Failed); }
        Ok(self.pages.allocate_page_id()?)
    }

    pub fn read_page(&mut self, id: u64) -> Result<DiskPage, ManifestError> {
        if self.failed { return Err(ManifestError::Failed); }
        Ok(self.pages.read_page(id)?)
    }

    pub fn publish(&mut self, new_pages: &[DiskPage], root_id: u64)
        -> Result<RootManifest, ManifestError>
    {
        self.publish_with_hook(new_pages, root_id, |_| Ok(()))
    }

    /// Hooks execute AFTER the named syscall boundary for deterministic fault
    /// injection. They must not be used to claim actual power-loss durability.
    pub fn publish_with_hook<F>(&mut self, new_pages: &[DiskPage], root_id: u64, mut hook: F)
        -> Result<RootManifest, ManifestError>
    where F: FnMut(CommitBoundary) -> io::Result<()>
    {
        if self.failed { return Err(ManifestError::Failed); }
        if !cfg!(unix) { return Err(ManifestError::UnsupportedPlatform); }
        let next_generation = self.committed.map_or(Some(1), |m| m.generation.checked_add(1))
            .ok_or(ManifestError::GenerationExhausted)?;
        // Validate every record before touching storage. Root must be new,
        // preventing accidental republishing of an older generation.
        let mut unique = HashSet::new();
        if new_pages.is_empty()
            || !new_pages.iter().any(|p| p.id == root_id)
            || new_pages.iter().any(|p| p.generation != next_generation
                || !unique.insert(p.id) || btree_disk::encode(p).is_err())
        {
            return Err(ManifestError::Malformed);
        }
        let manifest = RootManifest { generation: next_generation, root_id };
        let encoded = encode_manifest(manifest)?;
        let outcome = (|| -> Result<(), ManifestError> {
            for page in new_pages { self.pages.append_page(page)?; }
            hook(CommitBoundary::PagesWritten)?;
            self.pages.sync()?;
            hook(CommitBoundary::DataSynced)?;

            // Same-directory temporary manifest; create_new prevents reusing
            // an orphan left by an interrupted earlier attempt.
            let (temp_path, mut file) = {
                let mut created = None;
                for _ in 0..16 {
                    let nonce = TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
                    let temp = parent(&self.manifest_path).join(format!(
                        ".opdb-btree-root-{}-{}.tmp", std::process::id(), nonce
                    ));
                    match OpenOptions::new().write(true).create_new(true).open(&temp) {
                        Ok(file) => { created = Some((temp, file)); break; }
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                        Err(e) => return Err(ManifestError::Io(e)),
                    }
                }
                created.ok_or_else(|| ManifestError::Io(io::Error::new(
                    io::ErrorKind::AlreadyExists, "temporary manifest names exhausted"
                )))?
            };
            file.write_all(&encoded)?;
            hook(CommitBoundary::TempWritten)?;
            file.sync_all()?;
            hook(CommitBoundary::TempSynced)?;
            drop(file);
            fs::rename(&temp_path, &self.manifest_path)?;
            hook(CommitBoundary::Renamed)?;
            sync_directory(parent(&self.manifest_path))?;
            hook(CommitBoundary::DirectorySynced)?;
            Ok(())
        })();
        if let Err(error) = outcome {
            // Once writes have begun, even an apparently harmless error can
            // leave an uncertain root, orphan pages, or an incomplete temp.
            self.failed = true;
            return Err(error);
        }
        self.committed = Some(manifest);
        Ok(manifest)
    }
}

#[cfg(unix)]
#[derive(Clone)]
pub struct PinnedRoot {
    manifest: RootManifest,
    reader: btree_disk::PageReader,
    _owner_lock: std::sync::Arc<OwnedLock>,
}

#[cfg(unix)]
impl PinnedRoot {
    pub fn root(&self) -> RootManifest {
        self.manifest
    }

    pub fn read_page(&self, id: u64) -> Result<DiskPage, ManifestError> {
        let page = self.reader.read_page(id)?;
        if page.generation > self.manifest.generation {
            return Err(ManifestError::Malformed);
        }
        if page.id == self.manifest.root_id && page.generation != self.manifest.generation {
            return Err(ManifestError::Malformed);
        }
        Ok(page)
    }

    /// Ordered range scan over the pinned root: returns keys with
    /// `lower <= key < upper` in ascending order together with the number of
    /// pages actually read through `read_page`. Inverted bounds return an
    /// empty result and zero pages without reading any page. Any page read
    /// failure is surfaced as an error rather than a partial result.
    pub fn range_with_page_count(
        &self, lower: Option<&[u8]>, upper: Option<&[u8]>,
    ) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, usize), ManifestError> {
        if matches!((lower, upper), (Some(a), Some(b)) if a > b) {
            return Ok((Vec::new(), 0));
        }
        let mut results = Vec::new();
        let mut pages = 0usize;
        self.walk_range(
            self.manifest.root_id, lower, upper, &mut results, &mut pages,
        )?;
        Ok((results, pages))
    }

    fn walk_range(
        &self, id: u64, lower: Option<&[u8]>, upper: Option<&[u8]>,
        out: &mut Vec<(Vec<u8>, Vec<u8>)>, visited: &mut usize,
    ) -> Result<(), ManifestError> {
        let page = self.read_page(id)?;
        *visited += 1;
        let has_children = !page.children.is_empty();
        for (index, (key, value)) in page.entries.iter().enumerate() {
            if has_children {
                // Child index is strictly between the previous and current
                // separator. Equal query bounds cannot intersect it.
                let past_lower = index == 0
                    || upper.is_none_or(|hi| hi > page.entries[index - 1].0.as_slice());
                let before_upper = lower.is_none_or(|lo| lo < key.as_slice());
                if past_lower && before_upper {
                    self.walk_range(
                        page.children[index], lower, upper, out, visited,
                    )?;
                }
            }
            if lower.is_none_or(|lo| key.as_slice() >= lo)
                && upper.is_none_or(|hi| key.as_slice() < hi)
            {
                out.push((key.clone(), value.clone()));
            }
        }
        if has_children {
            let last = page.entries.last().expect("validated nonempty branch");
            if upper.is_none_or(|hi| hi > last.0.as_slice()) {
                self.walk_range(
                    *page.children.last().unwrap(), lower, upper, out, visited,
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
impl RootPublisher {
    pub fn snapshot(&self, index_budget_bytes: usize) -> Result<PinnedRoot, ManifestError> {
        if self.failed {
            return Err(ManifestError::Failed);
        }
        let manifest = match self.committed {
            Some(manifest) => manifest,
            None => return Err(ManifestError::Malformed),
        };
        if manifest.generation == 0 {
            return Err(ManifestError::Malformed);
        }
        let reader = self.pages.reader_snapshot(index_budget_bytes)?;
        Ok(PinnedRoot {
            manifest,
            reader,
            _owner_lock: std::sync::Arc::clone(&self._owner_lock),
        })
    }
}

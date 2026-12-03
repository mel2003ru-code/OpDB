//! Private lifetime ownership: fork/dup descriptors must not extend an owner.
use std::fs::{File, TryLockError};
use std::ops::{Deref, DerefMut};

pub(crate) struct OwnedLock {
    file: File,
    acquiring_pid: u32,
}

impl OwnedLock {
    pub(crate) fn acquire(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self { file, acquiring_pid: std::process::id() })
    }
}

impl Deref for OwnedLock {
    type Target = File;
    fn deref(&self) -> &File { &self.file }
}

impl DerefMut for OwnedLock {
    fn deref_mut(&mut self) -> &mut File { &mut self.file }
}

impl Drop for OwnedLock {
    fn drop(&mut self) {
        // A fork-child destructor must not unlock its parent's live owner.
        // Using inherited database objects after fork is still unsupported.
        if self.acquiring_pid == std::process::id() {
            let _ = self.file.unlock(); // close remains fallback; never panic.
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs::OpenOptions;

    #[test]
    fn unwind_unlocks_but_foreign_process_destructor_does_not() {
        let path = std::env::temp_dir().join(format!("opdb089-guard-{}", std::process::id()));
        let open = || OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).unwrap();
        let mut guard = OwnedLock::acquire(open()).unwrap();
        let duplicate = guard.try_clone().unwrap();
        assert!(matches!(OwnedLock::acquire(open()), Err(TryLockError::WouldBlock)));
        // Simulate only the destructor's foreign-PID condition, not fork support.
        guard.acquiring_pid = std::process::id().wrapping_add(1);
        drop(guard);
        assert!(matches!(OwnedLock::acquire(open()), Err(TryLockError::WouldBlock)));
        duplicate.unlock().unwrap();
        drop(duplicate);
        let guard = OwnedLock::acquire(open()).unwrap();
        let duplicate = guard.try_clone().unwrap();
        assert!(std::panic::catch_unwind(move || {
            let _owner = guard;
            panic!("deliberate owner unwind");
        }).is_err());
        let next = OwnedLock::acquire(open()).unwrap();
        drop(duplicate);
        assert!(matches!(OwnedLock::acquire(open()), Err(TryLockError::WouldBlock)));
        drop(next);
        std::fs::remove_file(path).unwrap();
    }
}

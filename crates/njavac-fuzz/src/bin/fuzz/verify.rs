mod observer;
mod selftest;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
pub(crate) use observer::main_code_len;
pub(super) use observer::verify_observer;
pub(super) use selftest::selftest_roundtrip;
pub(super) use worker::{verify_task_isolation, verify_worker};

static NEXT_VERIFY_TEMP: AtomicU64 = AtomicU64::new(0);

pub(super) struct OwnedTempRoot {
    path: PathBuf,
}

impl OwnedTempRoot {
    pub(super) fn create(label: &str) -> Result<OwnedTempRoot, String> {
        const ATTEMPTS: usize = 64;
        for _ in 0..ATTEMPTS {
            let serial = NEXT_VERIFY_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "njavac-fuzz-{label}-{}-{serial}",
                std::process::id()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(OwnedTempRoot { path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "cannot create {label} temporary root {}: {error}",
                        path.display()
                    ));
                }
            }
        }
        Err(format!(
            "cannot allocate {label} temporary root after {ATTEMPTS} attempts"
        ))
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for OwnedTempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::OwnedTempRoot;

    #[test]
    fn owned_temp_root_creates_and_cleans_up_directory() {
        let temp_base = std::env::temp_dir();
        let path = {
            let temp = OwnedTempRoot::create("test").expect("allocate temporary root");
            assert!(temp.path().starts_with(&temp_base));
            assert!(temp.path().is_dir());
            temp.path().to_path_buf()
        };
        assert!(!path.exists());
    }
}

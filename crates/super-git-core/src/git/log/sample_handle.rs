//! Keep the verified file and ancestor handles alive across a fixed sample
//! read. These are read-only observations, never a Windows write generation.
use super::{invalid, windows_identity as native};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io;
use std::path::Path;

pub struct SampleHandle(native::Held);

impl SampleHandle {
    pub fn open(path: &Path, directory: bool) -> io::Result<Self> {
        if !directory {
            return native::read_exact(path).map(Self);
        }
        native::hold_directory(path).map(Self)
    }

    pub fn file(&self) -> &File {
        &self.0.file
    }

    pub fn stamp(&self) -> [u8; 32] {
        let id = &self.0.identity;
        Sha256::new()
            .chain_update(id.volume.to_le_bytes())
            .chain_update(id.id)
            .chain_update(id.created.to_le_bytes())
            .chain_update(id.size.to_le_bytes())
            .finalize()
            .into()
    }

    pub fn bytes(&self) -> io::Result<Vec<u8>> {
        if self.0.identity.directory {
            return Err(invalid("Expected a regular sample file."));
        }
        self.0.read_bounded(4096)
    }
}

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use baozi_core::SharedBytes;
use sha2::{Digest, Sha256};

use crate::SessionError;

use super::paths::{TempFile, io_error, metadata, open_file, read_file, require_dir, sync_dir};
use super::{FaultPoint, FsStore};
use crate::store::{ObjectKind, hex, object_corrupted, object_hash};

impl FsStore {
    fn object_path(&self, id: &str) -> Result<PathBuf, SessionError> {
        let bucket = self.directory("objects")?.join(&id[..2]);
        require_dir(&bucket)?;
        Ok(bucket.join(id))
    }

    pub(in crate::store) fn get_object(&self, id: &str) -> Result<SharedBytes, SessionError> {
        Ok(read_file(&self.object_path(id)?)?.into())
    }

    pub(in crate::store) fn put_object(
        &self,
        kind: ObjectKind,
        id: &str,
        bytes: &[u8],
    ) -> Result<(), SessionError> {
        let (temp, mut file) = TempFile::unique(&self.directory("tmp")?, "object")?;
        temp.write(&mut file, bytes)?;
        self.inject(FaultPoint::AfterObjectWriteBeforeSync)?;
        temp.sync(&file)?;
        drop(file);

        let bucket = self.prepare_bucket(&id[..2])?;
        let dest = bucket.join(id);
        match fs::hard_link(&temp.path, &dest) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                verify_existing(&dest, kind, id, bytes.len())?
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
                ) =>
            {
                match copy_new(&dest, bytes) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        verify_existing(&dest, kind, id, bytes.len())?
                    }
                    Err(error) => return Err(io_error(&dest, error)),
                }
            }
            Err(error) => return Err(io_error(&dest, error)),
        }
        temp.remove()?;
        sync_dir(&bucket)?;
        self.inject(FaultPoint::AfterObjectSyncBeforeHeadTmp)
    }

    fn prepare_bucket(&self, prefix: &str) -> Result<PathBuf, SessionError> {
        let objects = self.directory("objects")?;
        let bucket = objects.join(prefix);
        if metadata(&bucket)?.is_none() {
            match fs::create_dir(&bucket) {
                Ok(()) => self.inject(FaultPoint::AfterBucketCreateBeforeParentSync)?,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(io_error(&bucket, error)),
            }
        }
        require_dir(&bucket)?;
        // Another writer may have created the bucket without syncing this entry yet.
        sync_dir(&objects)?;
        Ok(bucket)
    }

    pub(in crate::store) fn artifact_chunk(
        &self,
        id: &str,
        byte_len: u64,
        raw_sha256: &str,
        offset: u64,
        size: usize,
    ) -> Result<Vec<u8>, SessionError> {
        let path = self.object_path(id)?;
        let mut file = open_file(&path, false)?;
        let end = offset + size as u64;
        let mut bytes = Vec::new();
        let mut raw = Sha256::new();
        verify_stream(
            &path,
            &mut file,
            ObjectKind::Artifact,
            id,
            byte_len,
            |position, block| {
                raw.update(block);
                let from = position.max(offset);
                let to = (position + block.len() as u64).min(end);
                if from < to {
                    bytes.extend_from_slice(
                        &block[(from - position) as usize..(to - position) as usize],
                    );
                }
            },
        )?;
        if hex(&raw.finalize()) != raw_sha256 {
            return Err(object_corrupted(id));
        }
        Ok(bytes)
    }
}

fn copy_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    if let Err(error) = file.write_all(bytes) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    file.sync_all()
}

fn verify_existing(
    path: &Path,
    kind: ObjectKind,
    id: &str,
    length: usize,
) -> Result<(), SessionError> {
    // A racing copy fallback may have written all bytes without syncing them yet.
    // Windows requires a write-capable handle for FlushFileBuffers.
    let mut file = open_file(path, cfg!(windows))?;
    verify_stream(path, &mut file, kind, id, length as u64, |_, _| {})?;
    file.sync_all().map_err(|error| io_error(path, error))
}

fn verify_stream(
    path: &Path,
    file: &mut File,
    kind: ObjectKind,
    id: &str,
    byte_len: u64,
    mut on_block: impl FnMut(u64, &[u8]),
) -> Result<(), SessionError> {
    if file
        .metadata()
        .map_err(|error| io_error(path, error))?
        .len()
        != byte_len
    {
        return Err(object_corrupted(id));
    }
    let mut hash = object_hash(kind, byte_len);
    let mut buffer = [0; 32 * 1024];
    let mut position = 0;
    while position < byte_len {
        let size = (byte_len - position).min(buffer.len() as u64) as usize;
        let block = &mut buffer[..size];
        file.read_exact(block).map_err(|error| {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                object_corrupted(id)
            } else {
                io_error(path, error)
            }
        })?;
        hash.update(&*block);
        on_block(position, block);
        position += size as u64;
    }
    if file
        .read(&mut buffer[..1])
        .map_err(|error| io_error(path, error))?
        != 0
        || hex(&hash.finalize()) != id
    {
        return Err(object_corrupted(id));
    }
    Ok(())
}

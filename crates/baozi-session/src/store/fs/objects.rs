use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use baozi_core::SharedBytes;
use sha2::Digest;

use crate::store::{ObjectKind, ReadLength, hex, object_corrupted, object_hash};
use crate::{SessionControl, SessionError};

use super::paths::{
    TempFile, file_length, io_error, metadata, open_file, read_buffer, read_stream, require_dir,
    sync_dir,
};
use super::{FaultPoint, FsStore};

impl FsStore {
    fn object_path(&self, id: &str) -> Result<PathBuf, SessionError> {
        let bucket = self.directory("objects")?.join(&id[..2]);
        require_dir(&bucket)?;
        Ok(bucket.join(id))
    }

    pub(in crate::store) fn get_object(
        &self,
        kind: ObjectKind,
        id: &str,
        length: ReadLength,
        control: &SessionControl,
    ) -> Result<SharedBytes, SessionError> {
        let mut object = ObjectFile::open(self.object_path(id)?, id, kind, length, false)?;
        let mut bytes = read_buffer(object.byte_len)?;
        object.verify(control, |_, block| {
            bytes.extend_from_slice(block);
            Ok(())
        })?;
        Ok(bytes.into())
    }

    pub(in crate::store) fn visit_object(
        &self,
        kind: ObjectKind,
        id: &str,
        byte_len: u64,
        control: &SessionControl,
        on_block: impl FnMut(u64, &[u8]) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        let mut object = ObjectFile::open(
            self.object_path(id)?,
            id,
            kind,
            ReadLength::Exact(byte_len),
            false,
        )?;
        object.verify(control, on_block)
    }

    pub(in crate::store) fn put_object(
        &self,
        kind: ObjectKind,
        id: &str,
        bytes: &[u8],
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let (temp, mut file) = TempFile::unique(&self.directory("tmp")?, "object")?;
        temp.write(&mut file, bytes, control)?;
        self.inject(FaultPoint::AfterObjectWriteBeforeSync)?;
        temp.sync(&file)?;
        drop(file);

        let bucket = self.prepare_bucket(&id[..2])?;
        let dest = bucket.join(id);
        // Link and rename writers share this lock, including verification of an existing file.
        let _install = self.lock_install(control)?;
        if metadata(&dest)?.is_some() {
            verify_existing(dest, kind, id, bytes.len() as u64, control)?;
        } else {
            let linked = self
                .inject_io(FaultPoint::BeforeObjectHardLink)
                .and_then(|()| fs::hard_link(&temp.path, &dest));
            match linked {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    verify_existing(dest, kind, id, bytes.len() as u64, control)?;
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::Unsupported
                            | io::ErrorKind::PermissionDenied
                            | io::ErrorKind::CrossesDevices
                    ) =>
                {
                    self.install_copy(&bucket, &dest, bytes, control)?;
                }
                Err(error) => return Err(io_error(&dest, error)),
            }
        }
        temp.remove()?;
        sync_dir(&bucket)?;
        self.inject(FaultPoint::AfterObjectSyncBeforeHeadTmp)
    }

    fn install_copy(
        &self,
        bucket: &Path,
        dest: &Path,
        bytes: &[u8],
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        let (temp, mut file) = TempFile::unique(bucket, "object")?;
        temp.write(&mut file, bytes, control)?;
        self.inject(FaultPoint::AfterObjectCopyBeforeSync)?;
        temp.sync(&file)?;
        drop(file);
        control.check()?;
        // The caller checked the destination and holds INSTALL across both installation paths.
        temp.rename(dest)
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
}

fn verify_existing(
    path: PathBuf,
    kind: ObjectKind,
    id: &str,
    byte_len: u64,
    control: &SessionControl,
) -> Result<(), SessionError> {
    // Windows requires a write-capable handle for FlushFileBuffers.
    let mut object = ObjectFile::open(path, id, kind, ReadLength::Exact(byte_len), cfg!(windows))?;
    object.verify(control, |_, _| Ok(()))?;
    object
        .file
        .sync_all()
        .map_err(|error| io_error(&object.path, error))
}

struct ObjectFile<'a> {
    path: PathBuf,
    file: File,
    id: &'a str,
    kind: ObjectKind,
    byte_len: u64,
}

impl<'a> ObjectFile<'a> {
    fn open(
        path: PathBuf,
        id: &'a str,
        kind: ObjectKind,
        length: ReadLength,
        writable: bool,
    ) -> Result<Self, SessionError> {
        let file = open_file(&path, writable)?;
        let byte_len = file_length(&file, &path)?;
        if !length.accepts(byte_len) {
            return Err(object_corrupted(id));
        }
        Ok(Self {
            path,
            file,
            id,
            kind,
            byte_len,
        })
    }

    fn verify(
        &mut self,
        control: &SessionControl,
        mut on_block: impl FnMut(u64, &[u8]) -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        let mut hash = object_hash(self.kind, self.byte_len);
        read_stream(
            &self.path,
            &mut self.file,
            self.byte_len,
            control,
            |position, block| {
                hash.update(block);
                on_block(position, block)
            },
        )?;
        if hex(&hash.finalize()) != self.id {
            return Err(object_corrupted(self.id));
        }
        Ok(())
    }
}

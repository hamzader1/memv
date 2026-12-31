use crate::page_size;
use crate::sys::align_up;

use super::{Result, error::Error::*, sys::unix::MemvInner};
use std::fs::{OpenOptions, TryLockError};
use std::marker::PhantomData;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub trait Backing: std::fmt::Debug {
    fn grow(inner: &MemvInner, target_len: usize) -> Result<()>;
}
#[derive(Debug)]
pub struct Anon;

#[derive(Debug)]
pub struct FileBacked;

impl Backing for Anon {
    fn grow(inner: &MemvInner, target_len: usize) -> Result<()> {
        inner.mprotect(libc::PROT_READ | libc::PROT_WRITE, Some(target_len))?;
        Ok(())
    }
}
impl Backing for FileBacked {
    fn grow(inner: &MemvInner, target_len: usize) -> Result<()> {
        let Some(ref file) = inner.file else {
            return Err(MissingFile);
        };
        file.set_len(target_len as _)?;
        inner.mprotect(libc::PROT_READ | libc::PROT_WRITE, Some(target_len))?;
        Ok(())
    }
}

#[derive(Debug)]
pub struct Writer<B: Backing = Anon> {
    inner: Arc<MemvInner>,
    commited: usize,
    _m: PhantomData<B>,
}

impl Writer<Anon> {
    pub fn anon(max_len: usize) -> Result<Self> {
        let inner = Arc::new(MemvInner::map_anon(max_len)?);
        inner.mprotect(libc::PROT_NONE, None)?;
        Ok(Self {
            inner,
            commited: 0,
            _m: PhantomData,
        })
    }
}

#[allow(clippy::missing_safety_doc)]
impl Writer<FileBacked> {
    pub unsafe fn open<P: AsRef<Path>>(path: P, max_len: usize) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path.as_ref())?;

        match file.try_lock() {
            Ok(_) => {}
            Err(TryLockError::Error(e)) => return Err(Io(e)),
            Err(TryLockError::WouldBlock) => return Err(Locked),
        }
        let inner = Arc::new(MemvInner::map_file(file, max_len)?);
        inner.mprotect(libc::PROT_NONE, None)?;
        Ok(Self {
            inner,
            commited: 0,
            _m: PhantomData,
        })
    }

    pub fn sync(&mut self) -> Result<()> {
        let Some(ref file) = self.inner.file else {
            return Err(MissingFile);
        };
        file.sync_all()?;
        Ok(())
    }
}

impl<B: Backing> Writer<B> {
    pub fn append(&mut self, data: &[u8]) -> Result<Range<usize>> {
        let data_len = data.len();
        self.adjust_for(data_len)?;
        let start = self.inner.published.load(Ordering::Relaxed);
        let end = start + data_len;
        unsafe {
            std::ptr::copy(
                data.as_ptr(),
                self.inner.base.add(start) as *mut u8,
                data_len,
            );
        }
        self.inner.published.store(end, Ordering::Release);
        Ok(start..end)
    }

    pub fn publish(&mut self, n: usize) -> Result<()> {
        self.adjust_for(n)?;
        let curr = self.inner.published.load(Ordering::Relaxed);
        self.inner.published.store(curr + n, Ordering::Release);
        Ok(())
    }

    pub fn spare(&mut self, n: usize) -> Result<&mut [u8]> {
        self.adjust_for(n)?;
        unsafe {
            Ok(std::slice::from_raw_parts_mut(
                self.inner
                    .base
                    .add(self.inner.published.load(Ordering::Relaxed)) as _,
                n,
            ))
        }
    }
    fn adjust_for(&mut self, requested: usize) -> Result<()> {
        let remaining = self.inner.remaining();
        if remaining < requested {
            return Err(Full {
                remaining,
                requested,
            });
        }

        if self.inner.published.load(Ordering::Relaxed) + requested > self.commited {
            self.grow(requested)?;
        }

        Ok(())
    }

    pub fn reader(&self) -> Reader {
        Reader {
            inner: self.inner.clone(),
        }
    }
    fn grow(&mut self, n: usize) -> Result<()> {
        let required_len = self.inner.published.load(Ordering::Relaxed) + n;
        let target_len = align_up(required_len, page_size())?;
        B::grow(&self.inner, target_len)?;
        self.commited = target_len;
        Ok(())
    }
    pub(crate) fn as_raw_params(&self) -> (*mut u8, usize) {
        (self.inner.base.cast::<u8>(), self.inner.len())
    }

    pub fn write_with<R>(&mut self, n: usize, f: impl FnOnce(&mut [u8]) -> R) -> Result<R> {
        let buf = self.spare(n)?;
        let out = f(buf);
        self.publish(n)?;
        Ok(out)
    }
}

pub struct Reader {
    inner: Arc<MemvInner>,
}
impl Reader {
    pub fn len(&self) -> usize {
        self.inner.published.load(Ordering::Relaxed)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn as_slice(&self) -> &[u8] {
        unsafe {
            std::slice::from_raw_parts(
                self.inner.base as *const u8,
                self.inner.published.load(Ordering::Relaxed),
            )
        }
    }
}

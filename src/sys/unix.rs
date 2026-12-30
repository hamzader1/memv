use crate::Result;
use crate::error::Error::*;
use libc::{
    _SC_PAGE_SIZE, MAP_ANON, MAP_ANONYMOUS, MAP_FAILED, MAP_PRIVATE, MAP_SHARED, PROT_NONE,
    PROT_READ, PROT_WRITE, c_void,
};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::align_up;
#[derive(Debug)]
pub struct MemvInner {
    pub(crate) base: *mut c_void,

    len: usize,
    cap: usize,
    pub(crate) published: AtomicUsize,
    pub(crate) file: Option<File>,
}
impl MemvInner {
    fn new(file: Option<File>, len: usize, prot: libc::c_int, flags: libc::c_int) -> Result<Self> {
        if len == 0 {
            return Err(ZeroLength);
        }
        let fd = if let Some(file) = &file {
            file.as_raw_fd()
        } else {
            -1
        };

        let aligned_len = align_up(len, page_size())?;

        let ptr = unsafe { libc::mmap(std::ptr::null_mut(), aligned_len, prot, flags, fd, 0) };
        if ptr == MAP_FAILED {
            return Err(Io(std::io::Error::last_os_error()));
        }
        Ok(Self::from_raw_parts(ptr, len, aligned_len, file))
    }

    pub(crate) fn map_anon(len: usize) -> Result<Self> {
        Self::new(
            None,
            len,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
        )
    }
    pub(crate) fn map_file(file: File, len: usize) -> Result<Self> {
        Self::new(Some(file), len, PROT_READ | PROT_WRITE, MAP_SHARED)
    }
    pub(crate) fn map_file_copy(file: File) -> Result<Self> {
        let file_len = file.metadata()?.len();
        Self::new(
            Some(file),
            file_len as _,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE,
        )
    }
    fn from_raw_parts(ptr: *mut c_void, len: usize, cap: usize, file: Option<File>) -> Self {
        Self {
            base: ptr,
            len,
            cap,
            published: AtomicUsize::new(0),
            file,
        }
    }
    pub(crate) fn remaining(&self) -> usize {
        self.len - self.published.load(Ordering::Relaxed)
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn mprotect(&self, prot: libc::c_int, len: Option<usize>) -> Result<()> {
        let len = if let Some(len) = len { len } else { self.cap };
        if unsafe { libc::mprotect(self.base, len, prot) } == 0 {
            Ok(())
        } else {
            Err(Io(std::io::Error::last_os_error()))
        }
    }
}

pub fn page_size() -> usize {
    static PAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
    match PAGE_SIZE.load(Ordering::Relaxed) {
        0 => {
            let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize };
            PAGE_SIZE.store(page_size, Ordering::Relaxed);
            page_size
        }
        page_size => page_size,
    }
}

unsafe impl Sync for MemvInner {}
unsafe impl Send for MemvInner {}

impl Drop for MemvInner {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.base, self.cap) };
    }
}

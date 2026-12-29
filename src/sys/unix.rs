use crate::Result;
use crate::error::Error::*;
use libc::{
    _SC_PAGE_SIZE, MAP_ANON, MAP_FAILED, MAP_PRIVATE, PROT_NONE, PROT_READ, PROT_WRITE, c_void,
};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::align_up;

#[derive(Debug)]
pub(crate) struct MemvInner {
    pub(crate) base: *mut c_void,
    len: usize,
    cap: usize,
    pub(crate) published: AtomicUsize,
}
impl MemvInner {
    pub(crate) fn new_anon(len: usize) -> Result<Self> {
        let aligned_len = align_up(len, page_size())?;
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut::<c_void>(),
                aligned_len,
                PROT_WRITE | PROT_READ,
                MAP_ANON | MAP_PRIVATE,
                -1,
                0,
            )
        };
        if ptr == MAP_FAILED {
            return Err(Io(std::io::Error::last_os_error()));
        }
        Ok(Self::from_raw_parts(ptr, len, aligned_len))
    }
    fn from_raw_parts(ptr: *mut c_void, len: usize, cap: usize) -> Self {
        Self {
            base: ptr,
            len,
            cap,
            published: AtomicUsize::new(0),
        }
    }
    pub(crate) fn remaining(&self) -> usize {
        self.len - self.published.load(Ordering::Relaxed)
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn mprotect(&self, prot: libc::c_int, len: Option<usize>) -> Result<()> {
        let len = if let Some(len) = len { len } else { self.len };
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

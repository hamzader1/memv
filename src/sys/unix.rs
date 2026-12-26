use crate::error::Error;
use libc::{_SC_PAGE_SIZE, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};

struct MemvInner {
    base: *mut c_void,
    len: usize, /* aligned-up user's len*/
    cap: usize, /* user's original requested len */
    published: AtomicUsize,
}

pub fn page_size() -> usize {
    static PAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
    match PAGE_SIZE.load(Ordering::Relaxed) {
        0 => {
            println!("re-init");
            let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize };
            PAGE_SIZE.store(page_size, Ordering::Relaxed);
            page_size
        }
        page_size => {
            println!("cached");
            page_size
        }
    }
}


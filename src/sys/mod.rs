pub mod unix;
use libc::_SC_PAGE_SIZE;

use super::{Result, error::Error};

pub(crate) fn align_up(size: usize, align: usize) -> crate::error::Result<usize> {
    if !align.is_power_of_two() {
        return Err(Error::InvalidAlignment);
    }
    let res = size.checked_add(align - 1).map(|res| res & !(align - 1));
    res.ok_or(Error::InvalidAlignment)
}

#[inline(always)]
pub(crate) const fn align_up_unchecked(value: usize, alignment: usize) -> usize {
    debug_assert!(alignment.is_power_of_two());
    (value + alignment - 1) & !(alignment - 1)
}

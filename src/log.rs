use bytemuck::{Pod, Zeroable, bytes_of};
use crc32c::crc32c;
use std::fs::OpenOptions;
use std::path::Path;

use crate::error::Error;
use crate::sys::align_up;
use crate::{FileBacked, Result, Writer};

pub const MIN_SEGMENT_SIZE: u64 = 64 << 10;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct FileHeader {
    pub magic: [u8; 8],
    pub version: u32,
    pub endian: u8,
    pub _pad0: [u8; 3],
    pub base_seq: u64,
    pub segment_size: u64,
    pub schema_id: u64,
}

impl FileHeader {
    pub fn new(segment_size: u64) -> Self {
        Self {
            magic: *b"____MEMV",
            version: 1,
            endian: 0,
            _pad0: [0; 3],
            base_seq: 0,
            segment_size,
            schema_id: 0,
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct Checkpoint {
    pub magic: [u8; 8],
    pub version: u32,
    pub sealed: u8,
    pub _pad0: [u8; 3],
    pub sequence: u64,
    pub durable_len: u64,
    pub checksum: u32,
    pub _pad1: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Default)]
pub struct RecordHeader {
    pub len: u32,
    pub kind: u16,
    pub flags: u16,
    pub seq: u64,
    pub timestamp_ns: u64,
    pub crc32c: u32,
    pub reserved: u32,
}

const _: () = assert!(core::mem::size_of::<FileHeader>() == 40);
const _: () = assert!(core::mem::size_of::<Checkpoint>() == 40);
const _: () = assert!(core::mem::size_of::<RecordHeader>() == 32);

pub struct Log {
    writer: Writer<FileBacked>,
    seq: u64,
    epoch: u64,
    config: Options,
    offset: usize,
}

#[allow(clippy::missing_safety_doc)]
impl Log {
    pub unsafe fn open(dir: impl AsRef<Path>, options: Options) -> Result<Self> {
        if options.segment_size > options.max_total_size {
            return Err(Error::InvalidMaxTotalSize);
        }
        if options.segment_size < MIN_SEGMENT_SIZE {
            return Err(Error::InvalidSegmentSize);
        }

        /* For the time being ignore any related files in this DIR */

        let fileheader = FileHeader::new(options.segment_size);
        let file_name = format!("{}-{}.seg", fileheader.base_seq, curr_timestamp_ns());
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&file_name);

        let mut writer =
            unsafe { Writer::open(dir.as_ref().join(file_name), options.segment_size as _) }?;

        writer.append(bytes_of(&fileheader))?;
        Ok(Self {
            writer,
            seq: fileheader.base_seq,
            config: options,
            offset: 64 << 10,
            epoch: 0,
        })
    }
    pub fn append(&mut self, payload: &[u8]) -> Result<Position> {
        self.append_kind(0, payload)
    }

    pub fn append_kind(&mut self, kind: u16, payload: &[u8]) -> Result<Position> {
        if payload.len() + size_of::<RecordHeader>() > self.config.segment_size as _ {
            return Err(Error::TooLarge);
        }
        let mut recordheader = RecordHeader {
            len: payload.len() as u32,
            kind,
            flags: 0,
            seq: self.seq + 1,
            timestamp_ns: curr_timestamp_ns(),
            crc32c: 0,
            reserved: 0,
        };
        recordheader.crc32c = crc32c(payload);
        let padded = align_up(payload.len(), 8)?;

        let mapped = unsafe {
            let (base, len) = self.writer.as_raw_params();
            std::slice::from_raw_parts_mut(base, len)
        };
        write_at(&mut mapped[..], self.offset as _, bytes_of(&recordheader));
        write_at(
            &mut mapped[..],
            size_of::<RecordHeader>() + self.offset,
            payload,
        );
        self.seq += 1;
        self.offset += size_of::<RecordHeader>() + padded;
        Ok(Position::new(self.epoch, self.seq))
    }
}

pub struct Options {
    pub segment_size: u64,
    pub sync: SyncPolicy,
    pub max_total_size: u64,
    pub backpressure: Backpressure,
}

impl Options {
    pub fn new(segment_size: u64, max_total_size: u64, backpressure: Backpressure) -> Self {
        Self {
            segment_size,
            sync: SyncPolicy::Manual,
            max_total_size,
            backpressure,
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            segment_size: 64 << 20,
            sync: SyncPolicy::default(),
            max_total_size: 1024 << 20,
            backpressure: Backpressure::default(),
        }
    }
}

#[derive(Default)]
pub enum SyncPolicy {
    #[default]
    Manual,
}
#[derive(Default)]
pub enum Backpressure {
    DropOldest,
    #[default]
    Fail,
}

fn curr_timestamp_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

#[inline]
fn write_at(dst: &mut [u8], offset: usize, src: &[u8]) {
    dst[offset..offset + src.len()].copy_from_slice(src);
}

pub struct Position {
    epoch: u64,
    seq: u64,
}

impl Position {
    fn new(epoch: u64, seq: u64) -> Self {
        Self { epoch, seq }
    }
}

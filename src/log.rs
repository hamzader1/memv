use bytemuck::{Pod, Zeroable, bytes_of};
use crc32c::crc32c;
use cuffer;
use std::fs::OpenOptions;
use std::iter;
use std::path::Path;

use crate::error::Error;
use crate::sys::align_up;
use crate::{FileBacked, Reader, Result, Writer};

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
        let file_name = format!("{}-{}.seg", fileheader.base_seq, 0);

        let mut writer =
            unsafe { Writer::open(dir.as_ref().join(file_name), options.segment_size as _) }?;

        writer.write_with(64 << 10, |slice| {
            slice[..size_of::<FileHeader>()].copy_from_slice(bytes_of(&fileheader));
        })?;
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
        self.writer
            .write_with(padded + size_of::<RecordHeader>(), |mapped| {
                write_at(&mut mapped[..], 0, bytes_of(&recordheader));
                write_at(&mut mapped[..], size_of::<RecordHeader>(), payload);
            })?;

        self.seq += 1;
        Ok(Position::new(self.epoch, self.seq))
    }

    pub fn reader(&self) -> LogReader {
        LogReader {
            inner: self.writer.reader(),
            offset: 64 << 10,
            epoch: self.epoch,
        }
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

#[derive(Debug)]
pub struct Position {
    epoch: u64,
    seq: u64,
}

impl Position {
    fn new(epoch: u64, seq: u64) -> Self {
        Self { epoch, seq }
    }
}

#[derive(Debug)]
pub struct LogReader {
    inner: Reader,
    offset: usize,
    epoch: u64,
}

#[allow(clippy::should_implement_trait)] /* Remove ASAP */
impl LogReader {
    pub fn from_start(self) -> Self {
        Self {
            inner: self.inner,
            offset: 64 << 10,
            epoch: self.epoch,
        }
    }
    pub fn from_end(self) -> Self {
        let end = self.inner.len();
        Self {
            inner: self.inner,
            offset: end,
            epoch: self.epoch,
        }
    }
    pub fn next_record(&mut self) -> Result<Option<Record<'_>>> {
        let mut cursor = cuffer::Cursor::at(self.inner.as_slice(), self.offset)?;
        if cursor.is_empty() {
            return Ok(None);
        }
        let record_header = bytemuck::pod_read_unaligned::<RecordHeader>(
            cursor.read_slice(size_of::<RecordHeader>())?,
        );
        let payload = cursor.read_slice(record_header.len as _)?;
        let pad = align_up(record_header.len as usize, 8)? - record_header.len as usize;
        cursor.skip(pad)?;
        self.offset = cursor.position();

        Ok(Some(Record {
            kind: record_header.kind,
            timestamp_ns: record_header.timestamp_ns,
            position: Position::new(self.epoch, record_header.seq),
            payload,
        }))
    }
}

#[derive(Debug)]
pub struct Record<'a> {
    kind: u16,
    position: Position,
    payload: &'a [u8],
    timestamp_ns: u64,
}

impl<'a> Record<'a> {
    pub const fn len(&self) -> usize {
        self.payload.len()
    }
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn kind(&self) -> u16 {
        self.kind
    }
    pub fn timestamp_ns(&self) -> u64 {
        self.timestamp_ns
    }
    pub fn payload(&self) -> &'a [u8] {
        self.payload
    }
}

use std::io::ErrorKind;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Cursor(cuffer::Error),
    InvalidAlignment,
    MissingFile,
    ZeroLength,
    Locked,
    Full { remaining: usize, requested: usize },
    TooLarge,
    Corrupt,
    Poisoned,
    Lagged,
    Rewound,
    SchemaMismatch,
    UnknownVersion,
    Unsupported,
    InvalidSegmentSize,
    InvalidMaxTotalSize,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{}", e),
            Self::InvalidAlignment => write!(f, "invalid memory alignment"),
            Self::MissingFile => write!(f, "file-backed writer has no file"),
            Self::ZeroLength => write!(f, "zero-length mapping is not allowed"),
            Self::Locked => write!(f, "another writer has this log"),
            Self::Full {
                remaining,
                requested,
            } => {
                write!(
                    f,
                    "buffer full: requested {requested} bytes, only {remaining} remaining"
                )
            }
            Self::TooLarge => write!(f, "record or batch does not fit in a segment"),
            Self::Corrupt => write!(f, "damaged or corrupt data"),
            Self::Poisoned => write!(f, "writer is poisoned after a failed sync; reopen the log"),
            Self::Lagged => write!(f, "reader fell behind: required records were deleted"),
            Self::Rewound => write!(f, "saved position no longer exists after recovery"),
            Self::SchemaMismatch => write!(f, "schema id does not match this log"),
            Self::UnknownVersion => write!(f, "unknown or newer file format version"),
            Self::Unsupported => write!(f, "operation is not supported on this platform"),
            Self::InvalidSegmentSize => write!(f, "segment size must be at least 64 KiB"),
            Self::InvalidMaxTotalSize => write!(
                f,
                "max_total_size must be greater than or equal to segment_size"
            ),
            Self::Cursor(e) => write!(f, "{}", e),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<cuffer::Error> for Error {
    fn from(value: cuffer::Error) -> Self {
        Self::Cursor(value)
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

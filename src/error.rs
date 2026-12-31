use std::io::ErrorKind;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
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
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

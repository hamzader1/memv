#[derive(Debug)]
pub(crate) enum Error {
    Io(std::io::Error),
    InvalidAlignment,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{}", e),
            Self::InvalidAlignment => write!(f, "invalid memory alignment"),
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

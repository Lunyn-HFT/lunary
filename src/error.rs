use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
/// Structural, field, consumer and reader errors. Inspect the variant for programmatic handling.
#[non_exhaustive]
pub enum ParseError {
    InvalidMessageType(u8),
    TruncatedMessage {
        expected: usize,
        actual: usize,
    },
    InvalidLength {
        declared: usize,
    },
    InvalidHeader {
        reason: &'static str,
    },
    LengthMismatch {
        msg_type: u8,
        declared: usize,
        expected: usize,
    },
    InvalidArgument(String),
    InvalidUtf8 {
        field: &'static str,
    },
    InvalidTimestamp {
        value: u64,
    },
    InvalidField {
        field: &'static str,
    },
    StateError {
        reason: &'static str,
    },
    Io(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMessageType(code) => {
                write!(
                    f,
                    "Invalid message type: 0x{code:02X} ('{}')",
                    char::from(*code).escape_default()
                )
            }
            Self::TruncatedMessage { expected, actual } => {
                write!(f, "Truncated message: need {expected} bytes, have {actual}")
            }
            Self::InvalidLength { declared } => {
                write!(f, "Unsupported ITCH body length {declared}")
            }
            Self::InvalidHeader { reason } => write!(f, "Invalid header: {reason}"),
            Self::LengthMismatch {
                msg_type,
                declared,
                expected,
            } => write!(
                f,
                "Message length mismatch: declared {declared}, expected {expected} for type 0x{msg_type:02X}"
            ),
            Self::InvalidArgument(msg) => write!(f, "Invalid argument: {msg}"),
            Self::InvalidUtf8 { field } => write!(f, "Invalid UTF-8 in field '{field}'"),
            Self::InvalidTimestamp { value } => {
                write!(
                    f,
                    "Invalid timestamp: {value} nanoseconds (must be < 86,400,000,000,000)"
                )
            }
            Self::InvalidField { field } => write!(f, "Invalid ITCH field {field}"),
            Self::StateError { reason } => write!(f, "Parser state error: {reason}"),
            Self::Io(msg) => write!(f, "IO error: {msg}"),
        }
    }
}

impl std::error::Error for ParseError {}

impl From<std::io::Error> for ParseError {
    fn from(err: std::io::Error) -> Self {
        ParseError::Io(err.to_string())
    }
}

impl ParseError {
    #[inline]
    pub fn is_truncated(&self) -> bool {
        matches!(self, ParseError::TruncatedMessage { .. })
    }

    #[inline]
    pub fn is_corrupt(&self) -> bool {
        matches!(
            self,
            ParseError::InvalidMessageType(_)
                | ParseError::InvalidLength { .. }
                | ParseError::InvalidHeader { .. }
                | ParseError::LengthMismatch { .. }
                | ParseError::InvalidUtf8 { .. }
                | ParseError::InvalidTimestamp { .. }
                | ParseError::InvalidField { .. }
        )
    }
}

pub type Result<T> = std::result::Result<T, ParseError>;

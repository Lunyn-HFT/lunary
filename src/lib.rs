#![forbid(unsafe_code)]
//! Validated [Nasdaq TotalView-ITCH 5.0] (September 14, 2026) file-frame parser.
//! By default the parser also accepts historical participant state `E`.
//! Choose [`Validation::Current`] to reject it on a current feed.
//! [`Validation::AllowUnknownReasons`] preserves unlisted trading action reasons.
//!
//! Use [`try_read`] for a file or blocking reader through EOF.
//! Use [`LowLatency`] for live input and synchronous callbacks over borrowed slices.
//! Use [`scan`] for a complete slice of frames already in memory.
//! [`LowLatency::try_push`] and [`try_scan`] preserve your callback's error type.
//! Use [`trusted::scan`] only for a verified archive whose bytes have not changed.
//!
//! Each of these accepts a sequence of two-byte big-endian lengths and
//! ITCH bodies. Call [`LowLatency::finish`] at EOF to detect a truncated tail.
//! Use [`MessageRef::decode`] for a single unframed body. Use [`moldudp64::Session`]
//! to check downstream UDP datagrams. Feed gap recovery and order-book consistency belong to the caller.
//!
//! [Nasdaq TotalView-ITCH 5.0]: https://assets.ctfassets.net/mx0rke14e5yt/5Uz6MGJxbo4wRPou8KveFs/0c3143e52b4e9e586db7d9194c444326/9-14-26_TVITCH_5.0.pdf
//!
//! # Validated streaming
//!
//! ```
//! use lunary::{LowLatency, MessageRef, Validation};
//! let bytes = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
//! let mut stream = LowLatency::with_validation(Validation::Current);
//! let mut code = None;
//! for chunk in bytes.chunks(5) {
//!     stream.push(chunk, |event| {
//!         if let MessageRef::SystemEvent(e) = event {
//!             code = Some(e.event_code);
//!         }
//!         Ok(())
//!     })?;
//! }
//! assert_eq!(stream.finish()?.messages, 1);
//! assert_eq!(code, Some('O'));
//! # Ok::<(), lunary::StreamError>(())
//! ```
//!
//! Timestamps are nanoseconds since midnight. Numeric prices retain their wire
//! scale, including four decimal places for Price (4). Fixed ASCII fields
//! retain their padding. Convenience accessors trim trailing ASCII spaces.
//! See [`typed`] for checked order sides, trading states and Price (4) values.
//!
//! # Boundaries
//!
//! A stream delivers a valid prefix and stops at the first error. A packet
//! passes structural and field checks before any consumer runs. Checks do
//! not detect every changed value, authenticate a sender or establish that an
//! archive is complete. [`MessageRef::decode_raw`] skips field validation.
//! [`trusted`] assumes correct framing and skips field checks for local archives.

/// Parse failures and field diagnostics.
pub mod error;
mod frame;
/// Owned and borrowed records for every supported wire type.
pub mod messages;
pub mod moldudp64;
mod read_at;
mod stream;
pub mod trusted;
pub mod typed;
mod validation;
pub use typed::{Price4, Side, TradingState};
pub use validation::{Validation, is_known_trading_reason};

pub use error::{ParseError, Result};
pub use messages::{
    AddOrderMessage, AddOrderRef, AddOrderWithMpidMessage, AddOrderWithMpidRef, BrokenTradeMessage,
    BrokenTradeRef, CrossTradeMessage, CrossTradeRef, DirectListingMessage, DirectListingRef,
    IpoQuotingPeriodMessage, IpoQuotingPeriodRef, LuldAuctionCollarMessage, LuldAuctionCollarRef,
    MarketParticipantPositionMessage, MarketParticipantPositionRef, Message, MessageRef,
    MwcbDeclineLevelMessage, MwcbDeclineLevelRef, MwcbStatusMessage, MwcbStatusRef,
    NetOrderImbalanceMessage, NetOrderImbalanceRef, OperationalHaltMessage, OperationalHaltRef,
    OrderCancelMessage, OrderCancelRef, OrderDeleteMessage, OrderDeleteRef, OrderExecutedMessage,
    OrderExecutedRef, OrderExecutedWithPriceMessage, OrderExecutedWithPriceRef,
    OrderReplaceMessage, OrderReplaceRef, RegShoRestrictionMessage, RegShoRestrictionRef,
    RetailPriceImprovementMessage, RetailPriceImprovementRef, StockDirectoryMessage,
    StockDirectoryRef, StockTradingActionMessage, StockTradingActionRef, SystemEventMessage,
    SystemEventRef, ToOwnedMessage, TradeMessage, TradeRef, expected_length,
};
pub use stream::{
    LowLatency, Progress, StreamError, StreamResult, TryStreamError, scan, try_read, try_scan,
};

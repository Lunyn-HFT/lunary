#![forbid(unsafe_code)]
//! Validated [Nasdaq TotalView-ITCH 5.0] (September 14, 2026) file-frame parser.
//! Both modes also accept the legacy participant state `E` (Excused/Withdrawn).
//!
//! Use [`LowLatency`] for live input and synchronous callbacks over borrowed slices.
//! Use [`replay`] / [`Replay`] for finite [`std::io::Read`] sources that can be read
//! ahead without waiting for a callback.
//!
//! The input to both modes is a sequence of two-byte big-endian lengths and
//! ITCH bodies. Call [`LowLatency::finish`] at EOF to detect a truncated tail.
//! Use [`MessageRef::decode`] for a single unframed body. Use [`moldudp64::Session`]
//! to check downstream UDP datagrams. Feed gap recovery and order-book consistency belong to the caller.
//!
//! [Nasdaq TotalView-ITCH 5.0]: https://assets.ctfassets.net/mx0rke14e5yt/5Uz6MGJxbo4wRPou8KveFs/0c3143e52b4e9e586db7d9194c444326/9-14-26_TVITCH_5.0.pdf

mod concurrent;
pub mod error;
mod frame;
pub mod messages;
pub mod moldudp64;
mod replay;
mod stream;
mod validation;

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
pub use replay::{Replay, replay};
pub use stream::{LowLatency, Progress, StreamError, StreamResult};

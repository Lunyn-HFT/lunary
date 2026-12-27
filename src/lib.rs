#![forbid(unsafe_code)]
//! Validated Nasdaq TotalView-ITCH 5.0 (September 14, 2026) file-frame parser.
//!
//! Use [`LowLatency`] for synchronous incremental decoding of borrowed slices,
//! or [`replay`] / [`Replay`] for bounded-memory ordered decoding of any
//! [`std::io::Read`] source.

mod concurrent;
pub mod error;
mod frame;
pub mod messages;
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

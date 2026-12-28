use crate::error::{ParseError, Result};
use crate::{Validation, frame};
use std::marker::PhantomData;

#[inline(always)]
pub(crate) fn ascii_to_str<'a>(data: &'a [u8], field: &'static str) -> Result<&'a str> {
    std::str::from_utf8(data)
        .map(|s| s.trim_end_matches(' '))
        .map_err(|_| ParseError::InvalidUtf8 { field })
}

/// Convert a typed borrowed view into an independently owned record.
pub trait ToOwnedMessage {
    type Owned;
    fn to_owned_message(&self) -> Self::Owned;
}

struct Fields<'a>(&'a [u8]);
impl<'a> Fields<'a> {
    #[inline(always)]
    fn bytes<const N: usize>(&mut self) -> Option<&'a [u8; N]> {
        let (value, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(value)
    }

    #[inline(always)]
    fn code(&mut self) -> Option<char> {
        Some(self.bytes::<1>()?[0] as char)
    }

    #[inline(always)]
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(*self.bytes()?))
    }

    #[inline(always)]
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(*self.bytes()?))
    }
}

// Each entry describes both the borrowed and owned representations. Only
// fixed-width ASCII arrays need copying when retaining a message.
macro_rules! field_type {
    (code) => { char };
    (bytes($n:literal)) => { [u8; $n] };
    ($number:ident) => { $number };
    ($lt:lifetime, bytes($n:literal)) => { &$lt [u8; $n] };
    ($lt:lifetime, $kind:ident) => { field_type!($kind) };
}
macro_rules! own {
    ($value:expr, bytes) => {
        *$value
    };
    ($value:expr, $scalar:ident) => {
        $value
    };
}
macro_rules! text_access {
    (stock) => {
        pub fn stock_str(&self) -> Result<&str> {
            ascii_to_str(self.stock, "stock")
        }
    };
    (mpid) => {
        pub fn mpid_str(&self) -> Result<&str> {
            ascii_to_str(self.mpid, "mpid")
        }
    };
    (attribution) => {
        pub fn attribution_str(&self) -> Result<&str> {
            ascii_to_str(self.attribution, "attribution")
        }
    };
    ($other:ident) => {};
}
macro_rules! owned_text_access {
    (stock) => {
        pub fn stock_str(&self) -> Result<&str> {
            ascii_to_str(&self.stock, "stock")
        }
    };
    (mpid) => {
        pub fn mpid_str(&self) -> Result<&str> {
            ascii_to_str(&self.mpid, "mpid")
        }
    };
    (attribution) => {
        pub fn attribution_str(&self) -> Result<&str> {
            ascii_to_str(&self.attribution, "attribution")
        }
    };
    ($other:ident) => {};
}

// Keep framing, dispatch and borrowed/owned variants tied to one wire layout.
// Fields after the 11-byte common header are consumed in the order listed below.
macro_rules! layouts {
    ($($code:literal, $len:literal, $variant:ident, $owned:ident, $view:ident {
        $($field:ident: $read:ident $(($width:literal))?),* $(,)?
    })*) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        /// A decoded ITCH record that can outlive its input buffer.
        pub enum Message { $($variant($owned)),* }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        /// A view of an ITCH record. Fixed strings borrow the input buffer.
        pub enum MessageRef<'a> { $($variant($view<'a>)),* }

        $(
            #[derive(Debug, Clone, PartialEq, Eq)]
            #[doc = concat!("Owned ", stringify!($variant), " record. Body length in bytes is ", stringify!($len), ".")]
            pub struct $owned {
                pub stock_locate: u16,
                pub tracking_number: u16,
                pub timestamp: u64,
                $(pub $field: field_type!($read $(($width))?),)*
            }
            impl $owned {
                $(owned_text_access!($field);)*
            }
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            #[doc = concat!("Borrowed ", stringify!($variant), " record. Body length in bytes is ", stringify!($len), ".")]
            pub struct $view<'a> {
                pub stock_locate: u16,
                pub tracking_number: u16,
                pub timestamp: u64,
                $(pub $field: field_type!('a, $read $(($width))?),)*
                _marker: PhantomData<&'a [u8]>,
            }
            impl $view<'_> {
                $(text_access!($field);)*
                pub fn to_owned(&self) -> $owned {
                    $owned {
                        stock_locate: self.stock_locate,
                        tracking_number: self.tracking_number,
                        timestamp: self.timestamp,
                        $($field: own!(self.$field, $read),)*
                    }
                }
            }
            impl ToOwnedMessage for $view<'_> {
                type Owned = $owned;
                fn to_owned_message(&self) -> $owned { self.to_owned() }
            }
        )*

        pub(crate) const MAX_FRAME: usize = {
            let mut max = 0;
            $(if $len > max { max = $len; })*
            max + 2
        };
        pub(crate) const fn possible_length(len: usize) -> bool {
            false $(|| len == $len)*
        }

        /// Length includes the type and excludes the two-byte file prefix.
        pub const fn expected_length(code: u8) -> Option<usize> {
            match code { $($code => Some($len),)* _ => None }
        }

        impl Message {
            pub fn frame_len(&self) -> usize {
                match self { $(Self::$variant(_) => $len + 2),* }
            }
            pub fn msg_type(&self) -> u8 {
                match self { $(Self::$variant(_) => $code),* }
            }
            pub fn timestamp(&self) -> u64 {
                match self { $(Self::$variant(m) => m.timestamp),* }
            }
            pub fn stock_locate(&self) -> u16 {
                match self { $(Self::$variant(m) => m.stock_locate),* }
            }
        }

        impl<'a> MessageRef<'a> {
            /// Decode and validate a single ITCH body (starting with the message
            /// type byte, without the two-byte file length prefix).
            #[inline(always)]
            pub fn decode(body: &'a [u8]) -> Result<Self> {
                Self::decode_with(body, Validation::Compatible)
            }

            /// Decode a single body with explicit field rules.
            #[inline(always)]
            pub fn decode_with(body: &'a [u8], policy: Validation) -> Result<Self> {
                Self::check_body_length(body)?;
                Self::decode_frame_body(body, policy)
            }

            /// Decode a single ITCH body without applying feed-revision field checks.
            #[inline(always)]
            pub fn decode_raw(body: &'a [u8]) -> Result<Self> {
                Self::check_body_length(body)?;
                Self::decode_checked_body(body, None)
            }

            #[inline]
            fn check_body_length(body: &[u8]) -> Result<()> {
                let (&kind, _) = body.split_first().ok_or(ParseError::InvalidHeader {
                    reason: "empty ITCH body",
                })?;
                frame::check_length(kind, body.len())
            }

            #[inline(always)]
            pub(crate) fn decode_frame_body(body: &'a [u8], policy: Validation) -> Result<Self> {
                Self::decode_checked_body(body, Some(policy))
            }

            #[inline(always)]
            fn decode_checked_body(body: &'a [u8], validate: Option<Validation>) -> Result<Self> {
                let (&kind, rest) = body.split_first().ok_or(ParseError::InvalidHeader {
                    reason: "empty ITCH body",
                })?;
                let (hdr, payload) = rest.split_first_chunk::<10>().ok_or(
                    ParseError::InvalidHeader {
                        reason: "incomplete common header",
                    },
                )?;
                let stock_locate = u16::from_be_bytes([hdr[0], hdr[1]]);
                let tracking_number = u16::from_be_bytes([hdr[2], hdr[3]]);
                let timestamp =
                    u64::from_be_bytes([0, 0, hdr[4], hdr[5], hdr[6], hdr[7], hdr[8], hdr[9]]);
                let mut fields = Fields(payload);
                const BAD_PAYLOAD: ParseError = ParseError::InvalidHeader {
                    reason: "incorrect ITCH payload",
                };
                match kind {
                    $($code if body.len() == $len => {
                        let msg = Self::$variant($view {
                            stock_locate,
                            tracking_number,
                            timestamp,
                            $($field: fields.$read().ok_or(BAD_PAYLOAD)?,)*
                            _marker: PhantomData,
                        });
                        if !fields.0.is_empty() {
                            return Err(BAD_PAYLOAD);
                        }
                        // Validate while the variant is known to avoid a second dispatch.
                        if let Some(policy) = validate {
                            msg.validate_with(policy)?;
                        }
                        Ok(msg)
                    },)*
                    _ => Err(BAD_PAYLOAD),
                }
            }

            pub fn msg_type(&self) -> u8 {
                match self { $(Self::$variant(_) => $code),* }
            }
            pub fn timestamp(&self) -> u64 {
                match self { $(Self::$variant(m) => m.timestamp),* }
            }
            pub fn stock_locate(&self) -> u16 {
                match self { $(Self::$variant(m) => m.stock_locate),* }
            }
            #[inline(always)]
            pub fn to_owned(&self) -> Message {
                match self { $(Self::$variant(m) => Message::$variant(m.to_owned_message())),* }
            }
        }

        impl ToOwnedMessage for MessageRef<'_> {
            type Owned = Message;
            fn to_owned_message(&self) -> Message { self.to_owned() }
        }
    };
}

layouts! {
    b'S', 12, SystemEvent, SystemEventMessage, SystemEventRef {
        event_code: code
    }
    b'R', 39, StockDirectory, StockDirectoryMessage, StockDirectoryRef {
        stock: bytes(8),
        market_category: code,
        financial_status_indicator: code,
        round_lot_size: u32,
        round_lots_only: code,
        issue_classification: code,
        issue_sub_type: bytes(2),
        authenticity: code,
        short_sale_threshold_indicator: code,
        ipo_flag: code,
        luld_reference_price_tier: code,
        etp_flag: code,
        etp_leverage_factor: u32,
        inverse_indicator: code
    }
    b'H', 25, StockTradingAction, StockTradingActionMessage, StockTradingActionRef {
        stock: bytes(8),
        trading_state: code,
        reserved: code,
        reason: bytes(4)
    }
    b'Y', 20, RegShoRestriction, RegShoRestrictionMessage, RegShoRestrictionRef {
        stock: bytes(8),
        reg_sho_action: code
    }
    b'L', 26, MarketParticipantPosition, MarketParticipantPositionMessage, MarketParticipantPositionRef {
        mpid: bytes(4),
        stock: bytes(8),
        primary_market_maker: code,
        market_maker_mode: code,
        market_participant_state: code
    }
    b'V', 35, MwcbDeclineLevel, MwcbDeclineLevelMessage, MwcbDeclineLevelRef {
        level1: u64,
        level2: u64,
        level3: u64
    }
    b'W', 12, MwcbStatus, MwcbStatusMessage, MwcbStatusRef {
        breached_level: code
    }
    b'K', 28, IpoQuotingPeriod, IpoQuotingPeriodMessage, IpoQuotingPeriodRef {
        stock: bytes(8),
        ipo_quotation_release_time: u32,
        ipo_quotation_release_qualifier: code,
        ipo_price: u32
    }
    b'A', 36, AddOrder, AddOrderMessage, AddOrderRef {
        order_reference_number: u64,
        buy_sell_indicator: code,
        shares: u32,
        stock: bytes(8),
        price: u32
    }
    b'F', 40, AddOrderWithMpid, AddOrderWithMpidMessage, AddOrderWithMpidRef {
        order_reference_number: u64,
        buy_sell_indicator: code,
        shares: u32,
        stock: bytes(8),
        price: u32,
        attribution: bytes(4)
    }
    b'E', 31, OrderExecuted, OrderExecutedMessage, OrderExecutedRef {
        order_reference_number: u64,
        executed_shares: u32,
        match_number: u64
    }
    b'C', 36, OrderExecutedWithPrice, OrderExecutedWithPriceMessage, OrderExecutedWithPriceRef {
        order_reference_number: u64,
        executed_shares: u32,
        match_number: u64,
        printable: code,
        execution_price: u32
    }
    b'X', 23, OrderCancel, OrderCancelMessage, OrderCancelRef {
        order_reference_number: u64,
        cancelled_shares: u32
    }
    b'D', 19, OrderDelete, OrderDeleteMessage, OrderDeleteRef {
        order_reference_number: u64
    }
    b'U', 35, OrderReplace, OrderReplaceMessage, OrderReplaceRef {
        original_order_reference_number: u64,
        new_order_reference_number: u64,
        shares: u32,
        price: u32
    }
    b'P', 44, Trade, TradeMessage, TradeRef {
        order_reference_number: u64,
        buy_sell_indicator: code,
        shares: u32,
        stock: bytes(8),
        price: u32,
        match_number: u64
    }
    b'Q', 40, CrossTrade, CrossTradeMessage, CrossTradeRef {
        shares: u64,
        stock: bytes(8),
        cross_price: u32,
        match_number: u64,
        cross_type: code
    }
    b'B', 19, BrokenTrade, BrokenTradeMessage, BrokenTradeRef {
        match_number: u64
    }
    b'I', 50, NetOrderImbalance, NetOrderImbalanceMessage, NetOrderImbalanceRef {
        paired_shares: u64,
        imbalance_shares: u64,
        imbalance_direction: code,
        stock: bytes(8),
        far_price: u32,
        near_price: u32,
        current_reference_price: u32,
        cross_type: code,
        price_variation_indicator: code
    }
    b'N', 20, RetailPriceImprovement, RetailPriceImprovementMessage, RetailPriceImprovementRef {
        stock: bytes(8),
        interest_flag: code
    }
    b'J', 35, LuldAuctionCollar, LuldAuctionCollarMessage, LuldAuctionCollarRef {
        stock: bytes(8),
        auction_collar_reference_price: u32,
        upper_auction_collar_price: u32,
        lower_auction_collar_price: u32,
        auction_collar_extension: u32
    }
    b'O', 48, DirectListing, DirectListingMessage, DirectListingRef {
        stock: bytes(8),
        open_eligibility_status: code,
        minimum_allowable_price: u32,
        maximum_allowable_price: u32,
        near_execution_price: u32,
        near_execution_time: u64,
        lower_price_range_collar: u32,
        upper_price_range_collar: u32
    }
    b'h', 21, OperationalHalt, OperationalHaltMessage, OperationalHaltRef {
        stock: bytes(8),
        market_code: code,
        operational_halt_action: code
    }
}

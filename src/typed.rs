//! Checked access to individual ITCH fields on borrowed and owned records.
//!
//! The original fields remain available. Accessors check only the requested
//! field because raw decoding and public fields can bypass message validation.
//! Use [`crate::MessageRef::validate`] for a complete record.
//!
//! ```
//! use lunary::{AddOrderRef, Price4, Result, Side};
//!
//! fn order_terms(order: &AddOrderRef<'_>) -> Result<(Side, u32, Price4)> {
//!     Ok((order.side()?, order.shares, order.price4()?))
//! }
//! ```
//!
//! A price cannot be passed as a share count by accident.
//! ```compile_fail,E0308
//! use lunary::Price4;
//! fn submit(shares: u32, price: Price4) {}
//! let price = Price4::try_from(1_234_567).unwrap();
//! submit(price, 100);
//! ```
//!
//! A trading state cannot be passed as an order side.
//! ```compile_fail,E0308
//! use lunary::{Side, TradingState};
//! fn submit(side: Side) {}
//! submit(TradingState::Halted);
//! ```

use crate::{ParseError, Result, messages::*};

/// The side of an Add Order. Non-cross Trade messages always encode
/// `B` regardless of resting side, so they have no `side()` accessor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Buy,
    Sell,
}

impl TryFrom<char> for Side {
    type Error = ParseError;

    #[inline]
    fn try_from(code: char) -> Result<Self> {
        match code {
            'B' => Ok(Self::Buy),
            'S' => Ok(Self::Sell),
            _ => Err(ParseError::InvalidField { field: "side" }),
        }
    }
}

/// Stock Trading Action state, independent of the four-byte reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradingState {
    Halted,
    Paused,
    QuotationOnly,
    Trading,
}

impl TryFrom<char> for TradingState {
    type Error = ParseError;

    #[inline]
    fn try_from(code: char) -> Result<Self> {
        match code {
            'H' => Ok(Self::Halted),
            'P' => Ok(Self::Paused),
            'Q' => Ok(Self::QuotationOnly),
            'T' => Ok(Self::Trading),
            _ => Err(ParseError::InvalidField {
                field: "trading state",
            }),
        }
    }
}

/// ITCH Price (4) in ten-thousandths. The wire value 1_234_567 means
/// 123.4567. Zero is preserved, including any field-specific sentinel meaning.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Price4(u32);

impl Price4 {
    /// Exact integer from the wire, without rescaling or rounding.
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl TryFrom<u32> for Price4 {
    type Error = ParseError;

    #[inline]
    fn try_from(raw: u32) -> Result<Self> {
        if raw <= 2_000_000_000 {
            Ok(Self(raw))
        } else {
            Err(ParseError::InvalidField { field: "price (4)" })
        }
    }
}

// Keep both representations in lockstep without changing the wire schema.
macro_rules! accessors {
    ($view:ident, $owned:ident { $($method:ident: $ty:ident = $field:ident),+ $(,)? }) => {
        impl $view<'_> {
            $(accessors!(@method $method $ty $field);)+
        }
        impl $owned {
            $(accessors!(@method $method $ty $field);)+
        }
    };
    (@method $method:ident $ty:ident $field:ident) => {
        #[doc = concat!("Read `", stringify!($field), "` as a [`", stringify!($ty),
            "`]. Returns [`ParseError::InvalidField`] for an invalid value.")]
        #[inline]
        pub fn $method(&self) -> Result<$ty> {
            $ty::try_from(self.$field)
        }
    };
}

accessors!(
    AddOrderRef,
    AddOrderMessage {
        side: Side = buy_sell_indicator,
        price4: Price4 = price,
    }
);
accessors!(
    AddOrderWithMpidRef,
    AddOrderWithMpidMessage {
        side: Side = buy_sell_indicator,
        price4: Price4 = price,
    }
);
accessors!(
    StockTradingActionRef,
    StockTradingActionMessage {
        state: TradingState = trading_state,
    }
);
accessors!(
    OrderReplaceRef,
    OrderReplaceMessage {
        price4: Price4 = price
    }
);
accessors!(
    TradeRef,
    TradeMessage {
        price4: Price4 = price
    }
);
accessors!(
    IpoQuotingPeriodRef,
    IpoQuotingPeriodMessage {
        ipo_price4: Price4 = ipo_price
    }
);
accessors!(
    OrderExecutedWithPriceRef,
    OrderExecutedWithPriceMessage {
        execution_price4: Price4 = execution_price,
    }
);
accessors!(
    CrossTradeRef,
    CrossTradeMessage {
        cross_price4: Price4 = cross_price
    }
);
accessors!(
    NetOrderImbalanceRef,
    NetOrderImbalanceMessage {
        far_price4: Price4 = far_price,
        near_price4: Price4 = near_price,
        current_reference_price4: Price4 = current_reference_price,
    }
);
accessors!(
    LuldAuctionCollarRef,
    LuldAuctionCollarMessage {
        auction_collar_reference_price4: Price4 = auction_collar_reference_price,
        upper_auction_collar_price4: Price4 = upper_auction_collar_price,
        lower_auction_collar_price4: Price4 = lower_auction_collar_price,
    }
);
accessors!(
    DirectListingRef,
    DirectListingMessage {
        minimum_allowable_price4: Price4 = minimum_allowable_price,
        maximum_allowable_price4: Price4 = maximum_allowable_price,
        near_execution_price4: Price4 = near_execution_price,
        lower_price_range_collar4: Price4 = lower_price_range_collar,
        upper_price_range_collar4: Price4 = upper_price_range_collar,
    }
);

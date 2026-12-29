//! Compare one Lunary event with itch5's typed callback for that frame.
use itch5::{MessageHandler, Parser, messages::*};
use lunary::Message;
use std::{mem::discriminant, ops::ControlFlow};

struct Compare<'a> {
    event: &'a Message,
    matched: bool,
}

pub fn matches(event: &Message, frame: &[u8]) -> bool {
    let mut check = Compare {
        event,
        matched: false,
    };
    Parser::new(frame).parse_stream(&mut check).is_ok() && check.matched
}

// itch5 code enums lack PartialEq. Check the decoded variant here. wire::mismatch
// separately compares the exact original byte, including unknown code values.
macro_rules! code {
    ($r:ident, $m:ident, $field:ident, $ty:ident) => {
        discriminant(&$r.$field()) == discriminant(&$ty::from_byte($m.$field as u8))
    };
}

macro_rules! compare {
    ($callback:ident, $ty:ident, $variant:ident, $locate:ident, |$m:ident,$r:ident| $fields:expr) => {
        fn $callback(&mut self, $r: &$ty) -> ControlFlow<()> {
            self.matched = matches!(self.event, Message::$variant($m)
                if $m.stock_locate == $r.$locate()
                    && $m.tracking_number == $r.tracking_number()
                    && $m.timestamp == $r.timestamp().to_u64()
                    && ($fields));
            ControlFlow::Break(())
        }
    };
}

impl MessageHandler for Compare<'_> {
    compare!(
        on_system_event,
        SystemEvent,
        SystemEvent,
        stock_locate,
        |m, r| code!(r, m, event_code, SystemEventCode)
    );
    compare!(
        on_stock_directory,
        StockDirectory,
        StockDirectory,
        stock_locate,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && code!(r, m, market_category, MarketCategory)
            && code!(r, m, financial_status_indicator, FinancialStatusIndicator)
            && m.round_lot_size == r.round_lot_size()
            && code!(r, m, round_lots_only, RoundLotsOnly)
            && code!(r, m, issue_classification, IssueClassificationCode)
            && discriminant(&r.issue_sub_type())
                == discriminant(&IssueSubTypeCode::from_bytes(m.issue_sub_type))
            && code!(r, m, authenticity, Authenticity)
            && code!(
                r,
                m,
                short_sale_threshold_indicator,
                ShortSaleThresholdIndicator
            )
            && code!(r, m, ipo_flag, IpoFlag)
            && code!(r, m, luld_reference_price_tier, LuldReferencePriceTier)
            && code!(r, m, etp_flag, EtpFlag)
            && m.etp_leverage_factor == r.etp_leverage_factor()
            && code!(r, m, inverse_indicator, InverseIndicator)
    );
    compare!(
        on_stock_trading_action,
        StockTradingAction,
        StockTradingAction,
        stock_locate,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && code!(r, m, trading_state, TradingState)
            && m.reserved as u8 == r.reserved()
            && match r.reason() {
                TradingActionReason::Halted(x) | TradingActionReason::Paused(x) =>
                    x == TradingHaltReason::from_bytes(&m.reason),
                TradingActionReason::QuotationOnly(x) | TradingActionReason::Trading(x) =>
                    x == TradingResumptionReason::from_bytes(&m.reason),
                TradingActionReason::Unknown { reason_bytes, .. } => reason_bytes == m.reason,
            }
    );
    compare!(
        on_reg_sho_restriction,
        RegSHORestriction,
        RegShoRestriction,
        locate_code,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && code!(r, m, reg_sho_action, RegShoAction)
    );
    compare!(
        on_market_participant_position,
        MarketParticipantPosition,
        MarketParticipantPosition,
        stock_locate,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && m.mpid == r.mpid()
            && code!(r, m, primary_market_maker, PrimaryMarketMaker)
            && code!(r, m, market_maker_mode, MarketMakerMode)
            && code!(r, m, market_participant_state, MarketParticipantState)
    );
    compare!(
        on_mwcb_decline_level,
        MWCBDeclineLevel,
        MwcbDeclineLevel,
        stock_locate,
        |m, r| m.level1 == r.level_1().into_u64()
            && m.level2 == r.level_2().into_u64()
            && m.level3 == r.level_3().into_u64()
    );
    compare!(
        on_mwcb_status,
        MWCBStatus,
        MwcbStatus,
        stock_locate,
        |m, r| code!(r, m, breached_level, BreachedLevel)
    );
    compare!(
        on_quoting_period_update,
        QuotingPeriodUpdate,
        IpoQuotingPeriod,
        stock_locate,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && m.ipo_quotation_release_time == r.ipo_quotation_release_time()
            && code!(
                r,
                m,
                ipo_quotation_release_qualifier,
                IpoQuotationReleaseQualifier
            )
            && m.ipo_price == r.ipo_price().into_u32()
    );
    compare!(
        on_luld_auction_collar,
        LULDAuctionCollar,
        LuldAuctionCollar,
        stock_locate,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && m.auction_collar_reference_price == r.auction_collar_reference_price().into_u32()
            && m.upper_auction_collar_price == r.upper_auction_collar_price().into_u32()
            && m.lower_auction_collar_price == r.lower_auction_collar_price().into_u32()
            && m.auction_collar_extension == r.auction_collar_extension().into_u32()
    );
    compare!(
        on_operational_halt,
        OperationalHalt,
        OperationalHalt,
        stock_locate,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && code!(r, m, market_code, MarketCode)
            && code!(r, m, operational_halt_action, OperationalHaltAction)
    );
    compare!(
        on_add_order_no_mpid_attribution,
        AddOrderNoMPIDAttribution,
        AddOrder,
        stock_locate,
        |m, r| m.order_reference_number == r.order_reference_number()
            && code!(r, m, buy_sell_indicator, BuySellIndicator)
            && m.shares == r.shares()
            && m.stock == r.stock().to_u64().to_be_bytes()
            && m.price == r.price().into_u32()
    );
    compare!(
        on_add_order_with_mpid_attribution,
        AddOrderWithMPIDAttribution,
        AddOrderWithMpid,
        stock_locate,
        |m, r| m.order_reference_number == r.order_reference_number()
            && code!(r, m, buy_sell_indicator, BuySellIndicator)
            && m.shares == r.shares()
            && m.stock == r.stock().to_u64().to_be_bytes()
            && m.price == r.price().into_u32()
            && m.attribution == r.attribution()
    );
    compare!(
        on_order_executed,
        OrderExecuted,
        OrderExecuted,
        stock_locate,
        |m, r| m.order_reference_number == r.order_reference_number()
            && m.executed_shares == r.executed_shares()
            && m.match_number == r.match_number()
    );
    compare!(
        on_order_executed_with_price,
        OrderExecutedWithPrice,
        OrderExecutedWithPrice,
        stock_locate,
        |m, r| m.order_reference_number == r.order_reference_number()
            && m.executed_shares == r.executed_shares()
            && m.match_number == r.match_number()
            && code!(r, m, printable, Printable)
            && m.execution_price == r.execution_price().into_u32()
    );
    compare!(
        on_order_cancel,
        OrderCancel,
        OrderCancel,
        stock_locate,
        |m, r| m.order_reference_number == r.order_reference_number()
            && m.cancelled_shares == r.cancelled_shares()
    );
    compare!(
        on_order_delete,
        OrderDelete,
        OrderDelete,
        stock_locate,
        |m, r| m.order_reference_number == r.order_reference_number()
    );
    compare!(
        on_order_replace,
        OrderReplace,
        OrderReplace,
        stock_locate,
        |m, r| m.original_order_reference_number == r.original_order_reference_number()
            && m.new_order_reference_number == r.new_order_reference_number()
            && m.shares == r.shares()
            && m.price == r.price().into_u32()
    );
    compare!(on_trade, Trade, Trade, stock_locate, |m, r| m
        .order_reference_number
        == r.order_reference_number()
        && code!(r, m, buy_sell_indicator, BuySellIndicator)
        && m.shares == r.shares()
        && m.stock == r.stock().to_u64().to_be_bytes()
        && m.price == r.price().into_u32()
        && m.match_number == r.match_number());
    compare!(
        on_cross_trade,
        CrossTrade,
        CrossTrade,
        stock_locate,
        |m, r| m.shares == r.shares()
            && m.stock == r.stock().to_u64().to_be_bytes()
            && m.cross_price == r.cross_price().into_u32()
            && m.match_number == r.match_number()
            && code!(r, m, cross_type, CrossType)
    );
    compare!(
        on_broken_trade,
        BrokenTrade,
        BrokenTrade,
        stock_locate,
        |m, r| m.match_number == r.match_number()
    );
    compare!(
        on_net_order_imbalance_indicator,
        NetOrderImbalanceIndicator,
        NetOrderImbalance,
        stock_locate,
        |m, r| m.paired_shares == r.paired_shares()
            && m.imbalance_shares == r.imbalance_shares()
            && code!(r, m, imbalance_direction, ImbalanceDirection)
            && m.stock == r.stock().to_u64().to_be_bytes()
            && m.far_price == r.far_price().into_u32()
            && m.near_price == r.near_price().into_u32()
            && m.current_reference_price == r.current_reference_price().into_u32()
            && code!(r, m, cross_type, CrossType)
            && code!(r, m, price_variation_indicator, PriceVariationIndicator)
    );
    compare!(
        on_retail_price_improvement_indicator,
        RetailPriceImprovementIndicator,
        RetailPriceImprovement,
        stock_locate,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && code!(r, m, interest_flag, InterestFlag)
    );
    compare!(
        on_direct_listing_with_capital_raise_price_discovery,
        DirectListingwithCapitalRaisePriceDiscovery,
        DirectListing,
        stock_locate,
        |m, r| m.stock == r.stock().to_u64().to_be_bytes()
            && code!(r, m, open_eligibility_status, OpenEligibilityStatus)
            && m.minimum_allowable_price == r.minimum_allowable_price().into_u32()
            && m.maximum_allowable_price == r.maximum_allowable_price().into_u32()
            && m.near_execution_price == r.near_execution_price().into_u32()
            && m.near_execution_time == r.near_execution_time()
            && m.lower_price_range_collar == r.lower_price_range_collar().into_u32()
            && m.upper_price_range_collar == r.upper_price_range_collar().into_u32()
    );
}

#[test]
fn different_valid_fields_do_not_match() {
    let original = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    let event = lunary::MessageRef::decode(&original[2..])
        .unwrap()
        .to_owned();
    assert!(matches(&event, original));
    for (i, value) in [(13, b'Q'), (12, 2), (6, 3)] {
        let mut changed = *original;
        changed[i] = value;
        assert!(!matches(&event, &changed));
    }
}

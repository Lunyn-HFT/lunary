//! Compare decoded fields with the original bytes using the ITCH 5.0 offsets.
//! Keep this independent of the parser's layouts and out of the timed pass.
use lunary::Message;

trait WireValue {
    fn matches(&self, bytes: &[u8]) -> bool;
}

impl WireValue for u32 {
    fn matches(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(&self.to_be_bytes())
    }
}

impl WireValue for u64 {
    fn matches(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(&self.to_be_bytes())
    }
}

impl WireValue for char {
    fn matches(&self, bytes: &[u8]) -> bool {
        bytes.first().is_some_and(|&b| char::from(b) == *self)
    }
}

impl<const N: usize> WireValue for [u8; N] {
    fn matches(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(self)
    }
}

pub fn mismatch(message: &Message, body: &[u8]) -> Option<&'static str> {
    // Exhaustive destructuring makes a new message or field a compile error.
    macro_rules! layouts {
        ($($variant:ident($ty:ident), $kind:literal, $len:literal, $($at:literal => $field:ident),+;)+) => {
            match message {
                $(Message::$variant(lunary::$ty {
                    stock_locate, tracking_number, timestamp, $($field),+
                }) => {
                    if body.len() != $len {return Some("length")}
                    if body[0] != $kind {return Some("type")}
                    if body[1..3] != stock_locate.to_be_bytes() {return Some("stock_locate")}
                    if body[3..5] != tracking_number.to_be_bytes() {return Some("tracking_number")}
                    if *timestamp >= 1<<48 || body[5..11] != timestamp.to_be_bytes()[2..] {return Some("timestamp")}
                    $(if !$field.matches(&body[$at..]) {return Some(stringify!($field))})+
                    None
                },)+
            }
        };
    }

    layouts! {
        SystemEvent(SystemEventMessage), b'S', 12, 11 => event_code;
        StockDirectory(StockDirectoryMessage), b'R', 39, 11 => stock, 19 => market_category,
            20 => financial_status_indicator, 21 => round_lot_size, 25 => round_lots_only,
            26 => issue_classification, 27 => issue_sub_type, 29 => authenticity,
            30 => short_sale_threshold_indicator, 31 => ipo_flag, 32 => luld_reference_price_tier,
            33 => etp_flag, 34 => etp_leverage_factor, 38 => inverse_indicator;
        StockTradingAction(StockTradingActionMessage), b'H', 25, 11 => stock, 19 => trading_state,
            20 => reserved, 21 => reason;
        RegShoRestriction(RegShoRestrictionMessage), b'Y', 20, 11 => stock, 19 => reg_sho_action;
        MarketParticipantPosition(MarketParticipantPositionMessage), b'L', 26, 11 => mpid,
            15 => stock, 23 => primary_market_maker, 24 => market_maker_mode,
            25 => market_participant_state;
        MwcbDeclineLevel(MwcbDeclineLevelMessage), b'V', 35, 11 => level1, 19 => level2,
            27 => level3;
        MwcbStatus(MwcbStatusMessage), b'W', 12, 11 => breached_level;
        IpoQuotingPeriod(IpoQuotingPeriodMessage), b'K', 28, 11 => stock,
            19 => ipo_quotation_release_time, 23 => ipo_quotation_release_qualifier,
            24 => ipo_price;
        LuldAuctionCollar(LuldAuctionCollarMessage), b'J', 35, 11 => stock,
            19 => auction_collar_reference_price, 23 => upper_auction_collar_price,
            27 => lower_auction_collar_price, 31 => auction_collar_extension;
        OperationalHalt(OperationalHaltMessage), b'h', 21, 11 => stock, 19 => market_code,
            20 => operational_halt_action;
        AddOrder(AddOrderMessage), b'A', 36, 11 => order_reference_number,
            19 => buy_sell_indicator, 20 => shares, 24 => stock, 32 => price;
        AddOrderWithMpid(AddOrderWithMpidMessage), b'F', 40, 11 => order_reference_number,
            19 => buy_sell_indicator, 20 => shares, 24 => stock, 32 => price, 36 => attribution;
        OrderExecuted(OrderExecutedMessage), b'E', 31, 11 => order_reference_number,
            19 => executed_shares, 23 => match_number;
        OrderExecutedWithPrice(OrderExecutedWithPriceMessage), b'C', 36,
            11 => order_reference_number, 19 => executed_shares, 23 => match_number,
            31 => printable, 32 => execution_price;
        OrderCancel(OrderCancelMessage), b'X', 23, 11 => order_reference_number,
            19 => cancelled_shares;
        OrderDelete(OrderDeleteMessage), b'D', 19, 11 => order_reference_number;
        OrderReplace(OrderReplaceMessage), b'U', 35, 11 => original_order_reference_number,
            19 => new_order_reference_number, 27 => shares, 31 => price;
        Trade(TradeMessage), b'P', 44, 11 => order_reference_number, 19 => buy_sell_indicator,
            20 => shares, 24 => stock, 32 => price, 36 => match_number;
        CrossTrade(CrossTradeMessage), b'Q', 40, 11 => shares, 19 => stock, 27 => cross_price,
            31 => match_number, 39 => cross_type;
        BrokenTrade(BrokenTradeMessage), b'B', 19, 11 => match_number;
        NetOrderImbalance(NetOrderImbalanceMessage), b'I', 50, 11 => paired_shares,
            19 => imbalance_shares, 27 => imbalance_direction, 28 => stock, 36 => far_price,
            40 => near_price, 44 => current_reference_price, 48 => cross_type,
            49 => price_variation_indicator;
        RetailPriceImprovement(RetailPriceImprovementMessage), b'N', 20, 11 => stock,
            19 => interest_flag;
        DirectListing(DirectListingMessage), b'O', 48, 11 => stock, 19 => open_eligibility_status,
            20 => minimum_allowable_price, 24 => maximum_allowable_price,
            28 => near_execution_price, 32 => near_execution_time, 40 => lower_price_range_collar,
            44 => upper_price_range_collar;
    }
}

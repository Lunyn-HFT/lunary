// Single wire schema for both the validated and lazy representations.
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

//! Exercise the public API against independent ITCH body offsets, including
//! raw decodes and caller edits that bypass validation.
use lunary::{MessageRef, ParseError, Price4, Side, TradingState};

fn body(kind: u8) -> Vec<u8> {
    let mut data = &include_bytes!("data/mixed.itch")[..];
    while !data.is_empty() {
        let size = usize::from(u16::from_be_bytes([data[0], data[1]]));
        let (msg, rest) = data[2..].split_at(size);
        if msg[0] == kind {
            return msg.to_vec();
        }
        data = rest;
    }
    panic!("missing fixture for {}", kind as char);
}

#[test]
fn sides_and_states_match_validation_for_every_wire_byte() {
    for byte in 0..=255u8 {
        let side = match byte {
            b'B' => Ok(Side::Buy),
            b'S' => Ok(Side::Sell),
            _ => Err(ParseError::InvalidField { field: "side" }),
        };
        assert_eq!(Side::try_from(char::from(byte)), side);
        for &kind in b"AF" {
            let mut data = body(kind);
            data[19] = byte;
            assert_eq!(
                MessageRef::decode(&data).map(|_| ()),
                side.clone().map(|_| ())
            );
            match MessageRef::decode_raw(&data).unwrap() {
                MessageRef::AddOrder(m) => {
                    assert_eq!(m.side(), side);
                    assert_eq!(m.to_owned().side(), side);
                }
                MessageRef::AddOrderWithMpid(m) => {
                    assert_eq!(m.side(), side);
                    assert_eq!(m.to_owned().side(), side);
                }
                _ => unreachable!(),
            }
        }

        let state = match byte {
            b'H' => Ok(TradingState::Halted),
            b'P' => Ok(TradingState::Paused),
            b'Q' => Ok(TradingState::QuotationOnly),
            b'T' => Ok(TradingState::Trading),
            _ => Err(ParseError::InvalidField {
                field: "trading state",
            }),
        };
        let mut data = body(b'H');
        data[19] = byte;
        assert_eq!(
            MessageRef::decode(&data).map(|_| ()),
            state.clone().map(|_| ())
        );
        let MessageRef::StockTradingAction(m) = MessageRef::decode_raw(&data).unwrap() else {
            panic!()
        };
        assert_eq!(m.state(), state);
        assert_eq!(m.to_owned().state(), state);
    }
}

// Share one decode loop across all 18 fields. Expanding the always-inlined
// decoder once per offset in a single test can exhaust the debug test stack.
fn check_price(kind: u8, offset: usize, read: fn(MessageRef<'_>) -> [lunary::Result<Price4>; 2]) {
    let mut data = body(kind);
    for raw in [0u32, 1, 1_234_567, 2_000_000_000, 2_000_000_001, u32::MAX] {
        data[offset..offset + 4].copy_from_slice(&raw.to_be_bytes());
        let expected = if raw <= 2_000_000_000 {
            Ok(raw)
        } else {
            Err(ParseError::InvalidField { field: "price (4)" })
        };
        for actual in read(MessageRef::decode_raw(&data).unwrap()) {
            assert_eq!(
                actual.map(Price4::raw),
                expected,
                "type {}, offset {offset}, price {raw}",
                kind as char
            );
        }
        assert_eq!(MessageRef::decode(&data).map(|_| raw), expected);
    }
}

#[test]
fn every_price_accessor_checks_its_own_wire_field() {
    macro_rules! check {
        ($kind:literal, $variant:ident, $offset:literal, $method:ident) => {
            check_price($kind, $offset, |msg| {
                let MessageRef::$variant(m) = msg else {
                    panic!()
                };
                [m.$method(), m.to_owned().$method()]
            })
        };
    }
    check!(b'A', AddOrder, 32, price4);
    check!(b'F', AddOrderWithMpid, 32, price4);
    check!(b'P', Trade, 32, price4);
    check!(b'U', OrderReplace, 31, price4);
    check!(b'K', IpoQuotingPeriod, 24, ipo_price4);
    check!(b'C', OrderExecutedWithPrice, 32, execution_price4);
    check!(b'Q', CrossTrade, 27, cross_price4);
    check!(b'I', NetOrderImbalance, 36, far_price4);
    check!(b'I', NetOrderImbalance, 40, near_price4);
    check!(b'I', NetOrderImbalance, 44, current_reference_price4);
    check!(b'J', LuldAuctionCollar, 19, auction_collar_reference_price4);
    check!(b'J', LuldAuctionCollar, 23, upper_auction_collar_price4);
    check!(b'J', LuldAuctionCollar, 27, lower_auction_collar_price4);
    check!(b'O', DirectListing, 20, minimum_allowable_price4);
    check!(b'O', DirectListing, 24, maximum_allowable_price4);
    check!(b'O', DirectListing, 28, near_execution_price4);
    check!(b'O', DirectListing, 40, lower_price_range_collar4);
    check!(b'O', DirectListing, 44, upper_price_range_collar4);
}

#[test]
fn public_fields_remain_editable_and_are_checked_on_each_read() {
    let data = body(b'A');
    let MessageRef::AddOrder(mut order) = MessageRef::decode(&data).unwrap() else {
        panic!()
    };
    let mut owned = order.to_owned();
    let price: u32 = order.price;
    let side: char = order.buy_sell_indicator;
    assert_eq!(order.price4().unwrap().raw(), price);
    assert_eq!(owned.side(), Side::try_from(side));

    // Low byte equals B. Truncating a Unicode scalar would silently accept it.
    order.buy_sell_indicator = '\u{142}';
    assert_eq!(
        order.side(),
        Err(ParseError::InvalidField { field: "side" })
    );
    assert_eq!(order.price4().unwrap().raw(), price);
    owned.price = u32::MAX;
    assert!(owned.price4().is_err());
    assert_eq!(owned.side(), Side::try_from(side));
    assert!(TradingState::try_from('\u{148}').is_err());
    assert_eq!(size_of::<Price4>(), size_of::<u32>());
}

#[test]
fn qualified_call_preserves_an_existing_extension_method() {
    trait MyOrderExt {
        fn side(&self) -> char;
    }
    impl MyOrderExt for lunary::AddOrderRef<'_> {
        fn side(&self) -> char {
            self.buy_sell_indicator
        }
    }

    let data = body(b'A');
    let MessageRef::AddOrder(order) = MessageRef::decode(&data).unwrap() else {
        panic!()
    };
    assert_eq!(MyOrderExt::side(&order), order.buy_sell_indicator);
    assert_eq!(order.side(), Side::try_from(order.buy_sell_indicator));
}

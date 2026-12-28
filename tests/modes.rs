//! Independent Nasdaq TotalView-ITCH 5.0 (September 14, 2026) tests for
//! LowLatency and Replay: wire vectors, field policy, error/prefix parity,
//! backpressure bounds, cancellation, and clean worker shutdown.
use lunary::*;
#[path = "../src/bench/wire.rs"]
mod wire;
use std::io::{self, Read};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

trait Wire {
    fn put(self, dst: &mut [u8]);
}
impl Wire for u32 {
    fn put(self, d: &mut [u8]) {
        d[..4].copy_from_slice(&self.to_be_bytes());
    }
}
impl Wire for u64 {
    fn put(self, d: &mut [u8]) {
        d[..8].copy_from_slice(&self.to_be_bytes());
    }
}
impl Wire for char {
    fn put(self, d: &mut [u8]) {
        d[0] = self as u8;
    }
}
impl<const N: usize> Wire for [u8; N] {
    fn put(self, d: &mut [u8]) {
        d[..N].copy_from_slice(&self);
    }
}

/// Construct wire frames and expected structs independently of the crate's
/// length table and decoder, directly from Nasdaq TotalView-ITCH 5.0
/// (September 14, 2026) byte offsets.
fn independent_vectors() -> Vec<(Vec<u8>, Message)> {
    let mut pairs = Vec::new();
    macro_rules! case {
        ($kind:literal, $len:literal, $variant:ident, $ty:ident, $($at:literal => $field:ident = $value:expr),+) => {{
            let mut b = [0u8; $len];
            b[0] = $kind;
            let stock_locate: u16 = if b"SVWK".contains(&$kind) { 0 } else { 0x1234 };
            let tracking_number = 0xAB00u16 + pairs.len() as u16;
            let timestamp = 0x010203040506;
            b[1..3].copy_from_slice(&stock_locate.to_be_bytes());
            b[3..5].copy_from_slice(&tracking_number.to_be_bytes());
            b[5..11].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
            let m = $ty {
                stock_locate,
                tracking_number,
                timestamp,
                $($field: $value),+
            };
            $(m.$field.put(&mut b[$at..]);)+
            let bytes = [&($len as u16).to_be_bytes()[..], &b].concat();
            pairs.push((bytes, Message::$variant(m)));
        }};
    }
    let symbol = *b"ABCD    ";
    let order = 0x1122_3344_5566_7788u64;
    let trade = 0xF1E2_D3C4_B5A6_9788u64;
    let qty = 0x0102_0304u32;
    let px = 0x0003_8205u32;
    case!(b'S', 12, SystemEvent, SystemEventMessage, 11 => event_code = 'Q');
    case!(
        b'R', 39, StockDirectory, StockDirectoryMessage,
        11 => stock = symbol,
        19 => market_category = 'Q',
        20 => financial_status_indicator = 'N',
        21 => round_lot_size = 100,
        25 => round_lots_only = 'N',
        26 => issue_classification = 'C',
        27 => issue_sub_type = *b"C ",
        29 => authenticity = 'P',
        30 => short_sale_threshold_indicator = 'N',
        31 => ipo_flag = 'Z',
        32 => luld_reference_price_tier = '1',
        33 => etp_flag = 'N',
        34 => etp_leverage_factor = 0,
        38 => inverse_indicator = 'N'
    );
    case!(
        b'H', 25, StockTradingAction, StockTradingActionMessage,
        11 => stock = symbol,
        19 => trading_state = 'H',
        20 => reserved = ' ',
        21 => reason = *b"T1  "
    );
    case!(
        b'Y', 20, RegShoRestriction, RegShoRestrictionMessage,
        11 => stock = symbol,
        19 => reg_sho_action = '2'
    );
    case!(
        b'L', 26, MarketParticipantPosition, MarketParticipantPositionMessage,
        11 => mpid = *b"NSDQ",
        15 => stock = symbol,
        23 => primary_market_maker = 'Y',
        24 => market_maker_mode = 'N',
        25 => market_participant_state = 'A'
    );
    case!(
        b'V', 35, MwcbDeclineLevel, MwcbDeclineLevelMessage,
        11 => level1 = 511_331_000_000,
        19 => level2 = 412_670_000_000,
        27 => level3 = 391_320_000_000
    );
    case!(b'W', 12, MwcbStatus, MwcbStatusMessage, 11 => breached_level = '2');
    case!(
        b'K', 28, IpoQuotingPeriod, IpoQuotingPeriodMessage,
        11 => stock = symbol,
        19 => ipo_quotation_release_time = 34_200,
        23 => ipo_quotation_release_qualifier = 'A',
        24 => ipo_price = px
    );
    case!(
        b'J', 35, LuldAuctionCollar, LuldAuctionCollarMessage,
        11 => stock = symbol,
        19 => auction_collar_reference_price = px,
        23 => upper_auction_collar_price = px + 100,
        27 => lower_auction_collar_price = px - 100,
        31 => auction_collar_extension = 2
    );
    case!(
        b'h', 21, OperationalHalt, OperationalHaltMessage,
        11 => stock = symbol,
        19 => market_code = 'B',
        20 => operational_halt_action = 'T'
    );
    case!(
        b'A', 36, AddOrder, AddOrderMessage,
        11 => order_reference_number = order,
        19 => buy_sell_indicator = 'S',
        20 => shares = qty,
        24 => stock = symbol,
        32 => price = px
    );
    case!(
        b'F', 40, AddOrderWithMpid, AddOrderWithMpidMessage,
        11 => order_reference_number = order + 1,
        19 => buy_sell_indicator = 'B',
        20 => shares = qty,
        24 => stock = symbol,
        32 => price = px,
        36 => attribution = *b"ABCD"
    );
    case!(
        b'E', 31, OrderExecuted, OrderExecutedMessage,
        11 => order_reference_number = order,
        19 => executed_shares = qty,
        23 => match_number = trade
    );
    case!(
        b'C', 36, OrderExecutedWithPrice, OrderExecutedWithPriceMessage,
        11 => order_reference_number = order,
        19 => executed_shares = qty,
        23 => match_number = trade,
        31 => printable = 'Y',
        32 => execution_price = px
    );
    case!(
        b'X', 23, OrderCancel, OrderCancelMessage,
        11 => order_reference_number = order,
        19 => cancelled_shares = qty
    );
    case!(
        b'D', 19, OrderDelete, OrderDeleteMessage,
        11 => order_reference_number = order
    );
    case!(
        b'U', 35, OrderReplace, OrderReplaceMessage,
        11 => original_order_reference_number = order,
        19 => new_order_reference_number = order + 2,
        27 => shares = qty,
        31 => price = px
    );
    case!(
        b'P', 44, Trade, TradeMessage,
        11 => order_reference_number = 0,
        19 => buy_sell_indicator = 'B',
        20 => shares = qty,
        24 => stock = symbol,
        32 => price = px,
        36 => match_number = trade
    );
    case!(
        b'Q', 40, CrossTrade, CrossTradeMessage,
        11 => shares = 0x0000_0002_1234_5678,
        19 => stock = symbol,
        27 => cross_price = px,
        31 => match_number = trade,
        39 => cross_type = 'H'
    );
    case!(
        b'B', 19, BrokenTrade, BrokenTradeMessage,
        11 => match_number = trade
    );
    case!(
        b'I', 50, NetOrderImbalance, NetOrderImbalanceMessage,
        11 => paired_shares = 0x0000_0001_4455_6677,
        19 => imbalance_shares = 0x0000_0001_3322_1100,
        27 => imbalance_direction = 'B',
        28 => stock = symbol,
        36 => far_price = px + 1,
        40 => near_price = px + 2,
        44 => current_reference_price = px,
        48 => cross_type = 'C',
        49 => price_variation_indicator = 'L'
    );
    case!(
        b'N', 20, RetailPriceImprovement, RetailPriceImprovementMessage,
        11 => stock = symbol,
        19 => interest_flag = 'A'
    );
    case!(
        b'O', 48, DirectListing, DirectListingMessage,
        11 => stock = symbol,
        19 => open_eligibility_status = 'Y',
        20 => minimum_allowable_price = 80_000,
        24 => maximum_allowable_price = 180_000,
        28 => near_execution_price = 100_000,
        32 => near_execution_time = 0x0102_0304_0501,
        40 => lower_price_range_collar = 90_000,
        44 => upper_price_range_collar = 110_000
    );
    pairs
}

struct ChunkReader<'a> {
    data: &'a [u8],
    step: usize,
}

impl Read for ChunkReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.data.len().min(buf.len()).min(self.step);
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

fn run_low_latency(data: &[u8], chunk: usize) -> (Vec<Message>, StreamResult<Progress>) {
    let mut parser = LowLatency::new();
    let mut records = Vec::new();
    let result = if data.is_empty() {
        parser.push(data, |_| Ok(())).and_then(|()| parser.finish())
    } else {
        data.chunks(chunk)
            .try_for_each(|part| {
                parser.push(part, |m| {
                    records.push(m.to_owned());
                    Ok(())
                })
            })
            .and_then(|()| parser.finish())
    };
    (records, result)
}

fn run_replay(data: &[u8], workers: usize, step: usize) -> (Vec<Message>, StreamResult<Progress>) {
    let mut records = Vec::new();
    let result = Replay::new(workers)
        .unwrap()
        .run(ChunkReader { data, step }, |m| {
            records.push(m);
            Ok(())
        });
    (records, result)
}

#[test]
fn all_23_independent_vectors_match_in_low_latency_and_replay() {
    let (frames, expected): (Vec<_>, Vec<_>) = independent_vectors().into_iter().unzip();
    let input = frames.concat();
    assert_eq!((expected.len(), input.len()), (23, 740));

    let expected_progress = Progress {
        messages: 23,
        bytes: 740,
    };
    assert_eq!(
        run_low_latency(&input, input.len()),
        (expected.clone(), Ok(expected_progress))
    );
    for split in 0..=input.len() {
        let mut parser = LowLatency::new();
        let mut records = Vec::new();
        for part in [&input[..split], &input[split..]] {
            parser
                .push(part, |m| {
                    records.push(m.to_owned());
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(parser.finish().unwrap(), expected_progress);
        assert_eq!(records, expected, "two-part split {split}");
    }
    for chunk in [1, 3, 7, 13, 53] {
        assert_eq!(
            run_low_latency(&input, chunk),
            (expected.clone(), Ok(expected_progress)),
            "low-latency chunk {chunk}"
        );
    }
    for workers in [1, 2, 4] {
        for step in [1, 7, 13, 51, 740] {
            assert_eq!(
                run_replay(&input, workers, step),
                (expected.clone(), Ok(expected_progress)),
                "replay workers={workers} step={step}"
            );
        }
    }
}

#[test]
fn low_latency_borrows_contiguous_frames_without_copying() {
    let (add_frame, _) = independent_vectors()
        .into_iter()
        .find(|(f, _)| f[2] == b'A')
        .unwrap();
    let mut parser = LowLatency::new();
    let mut borrowed_ptr = None;
    parser
        .push(&add_frame, |msg| {
            let MessageRef::AddOrder(order) = msg else {
                panic!("expected AddOrder");
            };
            borrowed_ptr = Some(order.stock.as_ptr());
            Ok(())
        })
        .unwrap();
    parser.finish().unwrap();
    assert_eq!(borrowed_ptr, Some(add_frame[2 + 24..].as_ptr()));
}

#[test]
fn validated_decoders_match_separate_validation_for_every_single_byte_body_change() {
    for (mut frame, _) in independent_vectors() {
        // Keep the file length intact and try every value at each body offset.
        for pos in 2..frame.len() {
            let original = frame[pos];
            for value in 0..=u8::MAX {
                frame[pos] = value;
                let raw = MessageRef::decode_raw(&frame[2..]);
                if pos > 2 {
                    assert!(raw.is_ok(), "changing a field cannot break framing");
                }
                let expected = raw.and_then(|msg| {
                    // Verify explicit wire offsets even when policy rejects the message.
                    assert_eq!(wire::mismatch(&msg.to_owned(), &frame[2..]), None);
                    msg.validate()?;
                    Ok(msg.to_owned())
                });
                assert_eq!(
                    MessageRef::decode(&frame[2..]).map(|msg| msg.to_owned()),
                    expected
                );
                let contiguous = run_low_latency(&frame, frame.len());
                assert_eq!(run_low_latency(&frame, 1), contiguous);
                let (records, result) = contiguous;
                match expected {
                    Ok(message) => {
                        assert_eq!(records, [message]);
                        assert_eq!(result.unwrap().bytes, frame.len() as u64);
                    }
                    Err(error) => {
                        assert!(records.is_empty());
                        assert_eq!(result, Err(StreamError { offset: 0, error }));
                    }
                }
            }
            frame[pos] = original;
        }
    }
}

#[test]
fn sept_2026_field_policy_matches_in_both_modes() {
    let get = |kind| {
        independent_vectors()
            .into_iter()
            .find(|(f, _)| f[2] == kind)
            .unwrap()
            .0
    };

    // Stock locate 0 required on S, V, W, K; forbidden on per-security messages.
    for (frame, _) in independent_vectors() {
        let kind = frame[2];
        let mut flipped = frame.clone();
        if b"SVWK".contains(&kind) {
            flipped[3..5].copy_from_slice(&1u16.to_be_bytes());
        } else {
            flipped[3..5].fill(0);
        }
        let ll = run_low_latency(&flipped, flipped.len());
        let rp = run_replay(&flipped, 2, flipped.len());
        assert_eq!(ll, rp, "locate check for {}", kind as char);
        assert_eq!(
            ll.1,
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField {
                    field: "stock locate",
                },
            })
        );
    }

    // Cancelled IPO (K with qualifier 'C') requires zero time and zero price.
    let mut k_ok = get(b'K');
    k_ok[2 + 19..2 + 23].fill(0);
    k_ok[2 + 23] = b'C';
    k_ok[2 + 24..2 + 28].fill(0);
    assert_eq!(
        run_low_latency(&k_ok, k_ok.len()),
        run_replay(&k_ok, 2, k_ok.len())
    );
    assert!(run_low_latency(&k_ok, k_ok.len()).1.is_ok());

    let mut k_bad_time = k_ok.clone();
    k_bad_time[2 + 22] = 1;
    assert_eq!(
        run_low_latency(&k_bad_time, k_bad_time.len()),
        run_replay(&k_bad_time, 2, k_bad_time.len())
    );
    assert!(matches!(
        run_low_latency(&k_bad_time, k_bad_time.len()).1,
        Err(StreamError {
            offset: 0,
            error: ParseError::InvalidField {
                field: "IPO quotation release time",
            },
        })
    ));

    let mut k_bad_price = k_ok;
    k_bad_price[2 + 27] = 1;
    assert_eq!(
        run_low_latency(&k_bad_price, k_bad_price.len()),
        run_replay(&k_bad_price, 2, k_bad_price.len())
    );
    assert!(matches!(
        run_low_latency(&k_bad_price, k_bad_price.len()).1,
        Err(StreamError {
            offset: 0,
            error: ParseError::InvalidField { field: "IPO price" },
        })
    ));

    // Older ITCH 5.0 archives can also contain E (Excused/Withdrawn).
    let mut l = get(b'L');
    for valid in b"AEWSD" {
        l[2 + 25] = *valid;
        assert!(run_low_latency(&l, l.len()).1.is_ok());
        assert!(run_replay(&l, 2, l.len()).1.is_ok());
    }
    l[2 + 25] = b'X';
    assert_eq!(run_low_latency(&l, l.len()), run_replay(&l, 2, l.len()));
    assert!(matches!(
        run_low_latency(&l, l.len()).1,
        Err(StreamError {
            offset: 0,
            error: ParseError::InvalidField {
                field: "market participant state",
            },
        })
    ));

    // Preserve both bytes verbatim and continue delivering subsequent frames.
    l[2 + 25] = b'E';
    let mut h = get(b'H');
    h[2 + 20] = b'X';
    let feed = [l, h, get(b'S')].concat();
    let live = run_low_latency(&feed, 1);
    assert_eq!(live, run_replay(&feed, 2, 3));
    assert!(live.1.is_ok());
    assert!(matches!(
        live.0.as_slice(),
        [Message::MarketParticipantPosition(l), Message::StockTradingAction(h), Message::SystemEvent(_)]
            if l.market_participant_state == 'E' && h.reserved == 'X'
    ));

    // Stock Directory listing-dependent rules (Nasdaq ITCH 5.0 §1.2.1):
    // - Nasdaq-listed (Q, G, S) require Nasdaq financial status (non-space) and IPO flag (Y/N/Z).
    // - Non-Nasdaq-listed (N, A, P, M, Z, V, F) require space for financial status and IPO flag.
    // - Unavailable (' ') allows either.
    let mut r = get(b'R');
    for &category in b"QGS" {
        r[2 + 19] = category;
        r[2 + 20] = b'N';
        r[2 + 31] = b'Z';
        assert_eq!(run_low_latency(&r, r.len()), run_replay(&r, 2, r.len()));
        assert!(run_low_latency(&r, r.len()).1.is_ok());

        let mut bad_fsi = r.clone();
        bad_fsi[2 + 20] = b' ';
        assert_eq!(
            run_low_latency(&bad_fsi, bad_fsi.len()),
            run_replay(&bad_fsi, 2, bad_fsi.len())
        );
        assert!(matches!(
            run_low_latency(&bad_fsi, bad_fsi.len()).1,
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField {
                    field: "financial status",
                },
            })
        ));

        let mut bad_ipo = r.clone();
        bad_ipo[2 + 31] = b' ';
        assert_eq!(
            run_low_latency(&bad_ipo, bad_ipo.len()),
            run_replay(&bad_ipo, 2, bad_ipo.len())
        );
        assert!(matches!(
            run_low_latency(&bad_ipo, bad_ipo.len()).1,
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField { field: "IPO flag" },
            })
        ));
    }
    for &category in b"NAPMZVF" {
        r[2 + 19] = category;
        r[2 + 20] = b' ';
        r[2 + 31] = b' ';
        assert_eq!(run_low_latency(&r, r.len()), run_replay(&r, 2, r.len()));
        assert!(run_low_latency(&r, r.len()).1.is_ok());

        let mut bad_fsi = r.clone();
        bad_fsi[2 + 20] = b'N';
        assert_eq!(
            run_low_latency(&bad_fsi, bad_fsi.len()),
            run_replay(&bad_fsi, 2, bad_fsi.len())
        );
        assert!(matches!(
            run_low_latency(&bad_fsi, bad_fsi.len()).1,
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField {
                    field: "financial status",
                },
            })
        ));

        let mut bad_ipo = r.clone();
        bad_ipo[2 + 31] = b'Z';
        assert_eq!(
            run_low_latency(&bad_ipo, bad_ipo.len()),
            run_replay(&bad_ipo, 2, bad_ipo.len())
        );
        assert!(matches!(
            run_low_latency(&bad_ipo, bad_ipo.len()).1,
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField { field: "IPO flag" },
            })
        ));
    }
    r[2 + 19] = b' ';
    for &(fsi, ipo) in &[(b' ', b' '), (b'N', b'Z')] {
        r[2 + 20] = fsi;
        r[2 + 31] = ipo;
        assert_eq!(run_low_latency(&r, r.len()), run_replay(&r, 2, r.len()));
        assert!(run_low_latency(&r, r.len()).1.is_ok());
    }
    for &(fsi, ipo) in &[(b'N', b' '), (b' ', b'Z')] {
        r[2 + 20] = fsi;
        r[2 + 31] = ipo;
        assert_eq!(run_low_latency(&r, r.len()), run_replay(&r, 2, r.len()));
        assert!(matches!(
            run_low_latency(&r, r.len()).1,
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField { field: "IPO flag" },
            })
        ));
    }

    // Price (4) max 200,000.0000 and Timestamp max < 86_400_000_000_000.
    let mut a = get(b'A');
    a[2 + 32..2 + 36].copy_from_slice(&2_000_000_000u32.to_be_bytes());
    assert!(run_low_latency(&a, a.len()).1.is_ok());
    a[2 + 32..2 + 36].copy_from_slice(&2_000_000_001u32.to_be_bytes());
    assert_eq!(run_low_latency(&a, a.len()), run_replay(&a, 2, a.len()));
    assert!(matches!(
        run_low_latency(&a, a.len()).1,
        Err(StreamError {
            offset: 0,
            error: ParseError::InvalidField { field: "price (4)" },
        })
    ));

    let mut s = get(b'S');
    s[7..13].copy_from_slice(&86_400_000_000_000u64.to_be_bytes()[2..]);
    assert_eq!(run_low_latency(&s, s.len()), run_replay(&s, 2, s.len()));
    assert!(matches!(
        run_low_latency(&s, s.len()).1,
        Err(StreamError {
            offset: 0,
            error: ParseError::InvalidTimestamp {
                value: 86_400_000_000_000,
            },
        })
    ));
}

#[test]
fn malformed_truncated_and_multi_block_errors_match_identically() {
    let (frames, _) = independent_vectors()
        .into_iter()
        .unzip::<_, _, Vec<_>, Vec<_>>();
    let good = frames.concat();

    // Empty input.
    assert_eq!(run_low_latency(&[], 1), (vec![], Ok(Progress::default())));
    assert_eq!(run_replay(&[], 2, 1), (vec![], Ok(Progress::default())));

    // Every single malformed frame variant after a valid prefix and before a valid suffix.
    let mut bad_field = frames[0].clone();
    bad_field[13] = b'X';
    let mut bad_ts = frames[0].clone();
    bad_ts[7..13].copy_from_slice(&86_400_000_000_000u64.to_be_bytes()[2..]);

    let cases: &[&[u8]] = &[
        &[0xFF, 0xFF, b'S'],
        &[0x00, 0x0d, b'S'],
        &[0x00, 0x0c, b'?'],
        &[0x00, 0x0c, b'A'],
        &bad_field,
        &bad_ts,
    ];
    for bad in cases {
        let stream = [&good[..], bad, &good[..]].concat();
        let expected_ll = run_low_latency(&stream, stream.len());
        assert_eq!(expected_ll.0.len(), 23);
        assert_eq!(
            expected_ll.1.as_ref().unwrap_err().offset,
            good.len() as u64
        );
        assert_eq!(run_low_latency(&stream, 1), expected_ll);
        for workers in [1, 2, 4] {
            for step in [1, 17, stream.len()] {
                assert_eq!(
                    run_replay(&stream, workers, step),
                    expected_ll,
                    "workers={workers} step={step} bad={bad:?}"
                );
            }
        }
    }

    // All 717 non-empty partial cuts across all 23 message types.
    let mut cuts = 0usize;
    for frame in &frames {
        for cut in 1..frame.len() {
            let stream = [&frames[0][..], &frame[..cut]].concat();
            let ll = run_low_latency(&stream, 1);
            let rp = run_replay(&stream, 2, 7);
            assert_eq!(ll, rp);
            assert_eq!(ll.0.len(), 1);
            let err = ll.1.unwrap_err();
            assert_eq!(err.offset, frames[0].len() as u64);
            assert!(err.error.is_truncated());
            cuts += 1;
        }
    }
    assert_eq!(cuts, 717);

    // Multi-block stream (> 384 KiB) with corruption injected after 6 blocks.
    let prefix = good.repeat(600); // 444,000 bytes (> 6 * 64 KiB)
    let mut big = prefix.clone();
    big.extend_from_slice(&bad_field);
    big.extend_from_slice(&good);
    let ll = run_low_latency(&big, 64 * 1024);
    let rp = run_replay(&big, 4, 64 * 1024);
    assert_eq!(ll, rp);
    assert_eq!(ll.0.len(), 23 * 600);
    assert_eq!(
        ll.1,
        Err(StreamError {
            offset: prefix.len() as u64,
            error: ParseError::InvalidField {
                field: "event code",
            },
        })
    );
}

#[test]
fn callback_failure_matches_in_both_modes() {
    let (frames, _) = independent_vectors()
        .into_iter()
        .unzip::<_, _, Vec<_>, Vec<_>>();
    let stream = frames.concat().repeat(400); // 296,000 bytes, 9,200 records
    for stop_at in [0usize, 1, 25, 5_000] {
        let mut ll_records = Vec::new();
        let mut parser = LowLatency::new();
        let ll_res = parser
            .push(&stream, |m| {
                if ll_records.len() == stop_at {
                    return Err(ParseError::InvalidArgument("stop".into()));
                }
                ll_records.push(m.to_owned());
                Ok(())
            })
            .and_then(|()| parser.finish());

        let mut rp_records = Vec::new();
        let rp_res = Replay::new(4).unwrap().run(stream.as_slice(), |m| {
            if rp_records.len() == stop_at {
                return Err(ParseError::InvalidArgument("stop".into()));
            }
            rp_records.push(m);
            Ok(())
        });

        assert_eq!(ll_records, rp_records);
        assert_eq!(ll_res, rp_res);
        assert_eq!(ll_records.len(), stop_at);
        let expected_offset: u64 = ll_records.iter().map(|m| m.frame_len() as u64).sum();
        assert_eq!(
            ll_res.unwrap_err(),
            StreamError {
                offset: expected_offset,
                error: ParseError::InvalidArgument("stop".into()),
            }
        );
    }
}

#[test]
fn replay_retries_interrupted_and_reports_io_error_offset() {
    let event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    struct FlakyReader {
        chunks: Vec<io::Result<Vec<u8>>>,
        idx: usize,
    }
    impl Read for FlakyReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.idx >= self.chunks.len() {
                return Ok(0);
            }
            let item = std::mem::replace(&mut self.chunks[self.idx], Ok(Vec::new()));
            self.idx += 1;
            match item {
                Ok(bytes) => {
                    buf[..bytes.len()].copy_from_slice(&bytes);
                    Ok(bytes.len())
                }
                Err(e) => Err(e),
            }
        }
    }

    // Interrupted error must be retried seamlessly.
    let reader = FlakyReader {
        chunks: vec![
            Ok(event[..5].to_vec()),
            Err(io::Error::new(io::ErrorKind::Interrupted, "retry")),
            Ok(event[5..].to_vec()),
        ],
        idx: 0,
    };
    let mut msgs = Vec::new();
    let progress = Replay::new(2)
        .unwrap()
        .run(reader, |m| {
            msgs.push(m);
            Ok(())
        })
        .unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(
        progress,
        Progress {
            messages: 1,
            bytes: 14,
        }
    );

    // Hard I/O error mid-frame delivers prefix and reports total received bytes.
    let reader = FlakyReader {
        chunks: vec![
            Ok([&event[..], &event[..3]].concat()),
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "pipe closed")),
        ],
        idx: 0,
    };
    let mut msgs = Vec::new();
    let err = Replay::new(2)
        .unwrap()
        .run(reader, |m| {
            msgs.push(m);
            Ok(())
        })
        .unwrap_err();
    assert_eq!(msgs.len(), 1);
    assert_eq!(err.offset, 17);
    assert!(matches!(err.error, ParseError::Io(_)));
}

#[test]
fn replay_bounds_read_ahead_and_cancels_infinite_input_cleanly() {
    let event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    struct CountingRepeat {
        unit: Vec<u8>,
        offset: usize,
        limit: usize,
        read_bytes: Arc<AtomicUsize>,
    }
    impl Read for CountingRepeat {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let total = self.read_bytes.load(Ordering::SeqCst);
            if total >= self.limit {
                return Ok(0);
            }
            let n = buf.len().min(self.limit - total);
            for dst in &mut buf[..n] {
                *dst = self.unit[self.offset];
                self.offset = (self.offset + 1) % self.unit.len();
            }
            self.read_bytes.fetch_add(n, Ordering::SeqCst);
            Ok(n)
        }
    }

    // 4 MiB stream with slow consumer: read-ahead must stay strictly bounded
    // within (workers * 2 + 1) * (64 KiB + 52 B).
    let workers = 2;
    let max_window = (workers * 2 + 1) * (64 * 1024 + 52);
    let read_bytes = Arc::new(AtomicUsize::new(0));
    let reader = CountingRepeat {
        unit: event.to_vec(),
        offset: 0,
        limit: 4 * 1024 * 1024 / 14 * 14,
        read_bytes: read_bytes.clone(),
    };
    let mut delivered_bytes = 0usize;
    let progress = Replay::new(workers)
        .unwrap()
        .run(reader, |m| {
            let ahead = read_bytes
                .load(Ordering::SeqCst)
                .saturating_sub(delivered_bytes);
            assert!(
                ahead <= max_window,
                "unbounded read-ahead: {ahead} > {max_window}"
            );
            delivered_bytes += m.frame_len();
            Ok(())
        })
        .unwrap();
    assert_eq!(progress.bytes as usize, delivered_bytes);

    // Infinite stream cancelled mid-file stops within bounded read-ahead and
    // leaves no leaked worker threads.
    let read_bytes = Arc::new(AtomicUsize::new(0));
    let infinite = CountingRepeat {
        unit: event.to_vec(),
        offset: 0,
        limit: usize::MAX,
        read_bytes: read_bytes.clone(),
    };
    let mut count = 0usize;
    let err = Replay::new(4)
        .unwrap()
        .run(infinite, |_| {
            if count == 100 {
                return Err(ParseError::InvalidArgument("cancel".into()));
            }
            count += 1;
            Ok(())
        })
        .unwrap_err();
    assert_eq!(count, 100);
    assert_eq!(err.offset, 1400);
    let max_cancel_read = (4 * 2 + 1) * (64 * 1024 + 52);
    assert!(
        read_bytes.load(Ordering::SeqCst) <= max_cancel_read,
        "read {} > {max_cancel_read}",
        read_bytes.load(Ordering::SeqCst)
    );
    assert!(matches!(
        Replay::new(0),
        Err(ParseError::InvalidArgument(_))
    ));
    assert!(matches!(
        Replay::new(33),
        Err(ParseError::InvalidArgument(_))
    ));
}

#[test]
fn appendix_codes_in_both_modes() {
    // Wire values from appendices C, D and E, with padding added below.
    let get = |kind| {
        independent_vectors()
            .into_iter()
            .find(|(f, _)| f[2] == kind)
            .unwrap()
            .0
    };
    let mut feed = Vec::new();
    let mut push_codes = |kind, offset: usize, width: usize, codes: &str| {
        let mut frame = get(kind);
        for code in codes.split(',') {
            let field = &mut frame[2 + offset..2 + offset + width];
            field.fill(b' ');
            field[..code.len()].copy_from_slice(code.as_bytes());
            feed.extend_from_slice(&frame);
        }
    };
    push_codes(
        b'H',
        21,
        4,
        ",T1,T2,T5,T6,T8,T12,H4,H9,H10,H11,O1,LUDP,LUDS,MWC1,MWC2,MWC3,MWC0,IPO1,M1,M2,T3,T7,R4,R9,C3,C4,C9,C11,MWCQ,R1,R2,IPOQ,IPOE",
    );
    push_codes(b'R', 26, 1, "A,B,C,F,I,L,N,O,P,Q,R,S,T,U,V,W");
    push_codes(
        b'R',
        27,
        2,
        "A,AI,B,C,CB,CF,CL,CM,CO,CT,CU,CW,D,E,EG,EI,EM,EN,EU,F,FI,FL,G,I,IR,IW,IX,J,L,LL,M,MF,ML,MT,N,O,P,PP,PU,Q,R,RC,RF,RT,RU,S,SC,SI,T,TC,TU,U,V,W,WC,X,Y,Z",
    );
    let expected = run_low_latency(&feed, 1);
    assert_eq!(
        expected.1,
        Ok(Progress {
            messages: 34 + 16 + 58,
            bytes: feed.len() as u64
        })
    );
    assert_eq!(run_replay(&feed, 3, 127), expected);

    for (kind, pos, bad, field) in [
        (b'H', 21, &b"T1\0\0"[..], "reason"),
        (b'R', 26, b"D", "issue classification"),
        (b'R', 27, b"ZZ", "issue sub-type"),
    ] {
        let mut frame = get(kind);
        frame[2 + pos..2 + pos + bad.len()].copy_from_slice(bad);
        let failure = (
            vec![],
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField { field },
            }),
        );
        assert_eq!(run_low_latency(&frame, 2), failure);
        assert_eq!(run_replay(&frame, 2, 3), failure);
    }
}

#[test]
fn earliest_error_wins_over_later_invalid_header_or_io_failure() {
    let mut input = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O".repeat(5200);
    input[14 + 13] = b'X';
    input.extend_from_slice(&[0xff]);
    let first = run_low_latency(&input, 1);
    assert_eq!(first.0.len(), 1);
    assert_eq!(
        first.1,
        Err(StreamError {
            offset: 14,
            error: ParseError::InvalidField {
                field: "event code"
            }
        })
    );
    assert_eq!(run_replay(&input, 3, 65536), first);

    struct Failure;
    impl Read for Failure {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("later read failed"))
        }
    }
    input.pop();
    let mut actual = Vec::new();
    let res = replay(input.as_slice().chain(Failure), |m| {
        actual.push(m);
        Ok(())
    });
    assert_eq!((actual, res), first);
}

#[test]
fn benchmark_fixture_matches_the_independent_offsets() {
    let frames: Vec<_> = independent_vectors()
        .into_iter()
        .map(|(frame, _)| frame)
        .collect();
    assert_eq!(
        frames.concat(),
        include_bytes!("data/mixed.itch").as_slice()
    );
}

#[test]
fn sustained_malformed_input_and_slow_consumer_stay_bounded() {
    struct CountingGen<F> {
        read_bytes: Arc<AtomicUsize>,
        limit: usize,
        pos: usize,
        fill: F,
    }
    impl<F: FnMut(usize) -> u8> Read for CountingGen<F> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let total = self.read_bytes.load(Ordering::SeqCst);
            if total >= self.limit {
                return Ok(0);
            }
            let n = buf.len().min(self.limit - total);
            for dst in &mut buf[..n] {
                *dst = (self.fill)(self.pos);
                self.pos += 1;
            }
            self.read_bytes.fetch_add(n, Ordering::SeqCst);
            Ok(n)
        }
    }

    // 1. 16 MiB of invalid headers (0xFF) delivered 1 byte per read: Replay must
    // reject byte 0 on the very first read rather than filling 64 KiB first.
    let read_bytes = Arc::new(AtomicUsize::new(0));
    struct OneByteBad(Arc<AtomicUsize>);
    impl Read for OneByteBad {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            buf[0] = 0xFF;
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(1)
        }
    }
    let err = Replay::new(3)
        .unwrap()
        .run(OneByteBad(read_bytes.clone()), |_| Ok(()))
        .unwrap_err();
    assert_eq!(err.offset, 0);
    assert!(matches!(err.error, ParseError::InvalidHeader { .. }));
    assert_eq!(read_bytes.load(Ordering::SeqCst), 1);

    // 1b. 16 MiB of invalid headers in 64 KiB reads: stops after the first read.
    let read_bytes = Arc::new(AtomicUsize::new(0));
    let reader = CountingGen {
        read_bytes: read_bytes.clone(),
        limit: 16 * 1024 * 1024,
        pos: 0,
        fill: |_| 0xFF,
    };
    let err = Replay::new(3).unwrap().run(reader, |_| Ok(())).unwrap_err();
    assert_eq!(err.offset, 0);
    assert!(matches!(err.error, ParseError::InvalidHeader { .. }));
    assert!(
        read_bytes.load(Ordering::SeqCst) <= 64 * 1024,
        "read too much malformed input: {}",
        read_bytes.load(Ordering::SeqCst)
    );

    // 2. 16 MiB of valid-framed messages with bad field codes: Replay reads at most one window.
    let bad_event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01X";
    let read_bytes = Arc::new(AtomicUsize::new(0));
    let reader = CountingGen {
        read_bytes: read_bytes.clone(),
        limit: 16 * 1024 * 1024,
        pos: 0,
        fill: |i| bad_event[i % bad_event.len()],
    };
    let err = Replay::new(3).unwrap().run(reader, |_| Ok(())).unwrap_err();
    assert_eq!(err.offset, 0);
    assert_eq!(
        err.error,
        ParseError::InvalidField {
            field: "event code",
        }
    );
    let max_window = (3 * 2 + 1) * (64 * 1024 + 52);
    assert!(
        read_bytes.load(Ordering::SeqCst) <= max_window,
        "read {} > {max_window}",
        read_bytes.load(Ordering::SeqCst)
    );

    // 3. Extremely slow consumer over 1 MiB valid stream: read-ahead stays within one window.
    let good_event = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    let read_bytes = Arc::new(AtomicUsize::new(0));
    let total_bytes = (1024 * 1024 / good_event.len()) * good_event.len();
    let reader = CountingGen {
        read_bytes: read_bytes.clone(),
        limit: total_bytes,
        pos: 0,
        fill: |i| good_event[i % good_event.len()],
    };
    let mut delivered = 0usize;
    let mut seen = 0usize;
    let progress = Replay::new(2)
        .unwrap()
        .run(reader, |m| {
            let ahead = read_bytes.load(Ordering::SeqCst).saturating_sub(delivered);
            assert!(ahead <= (2 * 2 + 1) * (64 * 1024 + 52));
            delivered += m.frame_len();
            seen += 1;
            if seen.is_multiple_of(10_000) {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(progress.bytes as usize, total_bytes);
}

#[test]
fn multiple_simultaneous_errors_report_earliest_in_both_modes() {
    let good = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O";
    let bad_code = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01X";
    let mut bad_ts = *good;
    bad_ts[7..13].copy_from_slice(&86_400_000_000_000u64.to_be_bytes()[2..]);

    // Callback error on message 1 beats parse error on message 2 in the same block.
    let stream = [&good[..], &good[..], &bad_code[..], &bad_ts[..]].concat();
    let mut ll = LowLatency::new();
    let mut ll_seen = 0;
    let ll_err = ll
        .push(&stream, |_| {
            if ll_seen == 1 {
                return Err(ParseError::InvalidArgument("early stop".into()));
            }
            ll_seen += 1;
            Ok(())
        })
        .unwrap_err();
    let mut rp_seen = 0;
    let rp_err = Replay::new(3)
        .unwrap()
        .run(stream.as_slice(), |_| {
            if rp_seen == 1 {
                return Err(ParseError::InvalidArgument("early stop".into()));
            }
            rp_seen += 1;
            Ok(())
        })
        .unwrap_err();
    assert_eq!((ll_seen, &ll_err), (rp_seen, &rp_err));
    assert_eq!(ll_seen, 1);
    assert_eq!(
        rp_err,
        StreamError {
            offset: 14,
            error: ParseError::InvalidArgument("early stop".into()),
        }
    );

    // Earlier block field error beats later block timestamp error and later invalid header.
    let mut multi = good.repeat(5_000); // 70,000 bytes (spans blocks 0 and 1)
    multi[14 + 13] = b'X'; // block 0, offset 14
    let block1_pos = 4_800 * 14;
    multi[block1_pos..block1_pos + 14].copy_from_slice(&bad_ts);
    multi.extend_from_slice(&[0xFF, 0xFF, b'S']);
    let ll = run_low_latency(&multi, 64 * 1024);
    let rp = run_replay(&multi, 3, 64 * 1024);
    assert_eq!(ll, rp);
    assert_eq!(ll.0.len(), 1);
    assert_eq!(
        ll.1,
        Err(StreamError {
            offset: 14,
            error: ParseError::InvalidField {
                field: "event code",
            },
        })
    );
}

#[test]
fn all_six_types_absent_from_archive_slices_cover_every_code_and_bound() {
    let get = |kind| {
        independent_vectors()
            .into_iter()
            .find(|(f, _)| f[2] == kind)
            .unwrap()
            .0
    };
    let assert_ok = |frame: &[u8]| {
        let ll = run_low_latency(frame, 3);
        let rp = run_replay(frame, 2, 5);
        assert_eq!(ll, rp);
        assert!(ll.1.is_ok(), "expected ok for type {}", frame[2] as char);
    };
    let assert_field_err = |frame: &[u8], field: &'static str| {
        let ll = run_low_latency(frame, 3);
        let rp = run_replay(frame, 2, 5);
        assert_eq!(ll, rp);
        assert_eq!(
            ll.1,
            Err(StreamError {
                offset: 0,
                error: ParseError::InvalidField { field },
            })
        );
    };

    // W (MWCB Status, 12 B): breached_level in 1/2/3.
    let mut w = get(b'W');
    for &lvl in b"123" {
        w[2 + 11] = lvl;
        assert_ok(&w);
    }
    for &bad in b"04 " {
        w[2 + 11] = bad;
        assert_field_err(&w, "breached level");
    }

    // J (LULD Auction Collar, 35 B): 3 Price(4) fields + u32 extension.
    let mut j = get(b'J');
    j[2 + 31..2 + 35].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_ok(&j);
    for pos in [19usize, 23, 27] {
        let mut ok = j.clone();
        ok[2 + pos..2 + pos + 4].copy_from_slice(&2_000_000_000u32.to_be_bytes());
        assert_ok(&ok);
        let mut bad = j.clone();
        bad[2 + pos..2 + pos + 4].copy_from_slice(&2_000_000_001u32.to_be_bytes());
        assert_field_err(&bad, "price (4)");
    }
    let mut j_bad_stock = j;
    j_bad_stock[2 + 11..2 + 19].fill(b' ');
    assert_field_err(&j_bad_stock, "stock");

    // h (Operational Halt, 21 B): market_code Q/B/X x action H/T.
    let mut h = get(b'h');
    for &mkt in b"QBX" {
        for &act in b"HT" {
            h[2 + 19] = mkt;
            h[2 + 20] = act;
            assert_ok(&h);
        }
    }
    h[2 + 19] = b'N';
    assert_field_err(&h, "market code");
    h[2 + 19] = b'Q';
    h[2 + 20] = b'P';
    assert_field_err(&h, "operational halt action");

    // B (Broken Trade, 19 B): match_number u64 full range + locate/timestamp checks.
    let mut b_msg = get(b'B');
    for match_no in [0u64, u64::MAX] {
        b_msg[2 + 11..2 + 19].copy_from_slice(&match_no.to_be_bytes());
        assert_ok(&b_msg);
    }

    // N (Retail Price Improvement, 20 B): interest_flag B/S/A/N.
    let mut n = get(b'N');
    for &flag in b"BSAN" {
        n[2 + 19] = flag;
        assert_ok(&n);
    }
    for &bad in b"X " {
        n[2 + 19] = bad;
        assert_field_err(&n, "interest flag");
    }

    // O (Direct Listing with Capital Raise, 48 B): status Y/N, 5 Price(4) fields, u64 time.
    let mut o = get(b'O');
    o[2 + 32..2 + 40].copy_from_slice(&u64::MAX.to_be_bytes());
    for &status in b"YN" {
        o[2 + 19] = status;
        assert_ok(&o);
    }
    let mut o_bad_status = o.clone();
    o_bad_status[2 + 19] = b' ';
    assert_field_err(&o_bad_status, "open eligibility status");
    for pos in [20usize, 24, 28, 40, 44] {
        let mut ok = o.clone();
        ok[2 + pos..2 + pos + 4].copy_from_slice(&2_000_000_000u32.to_be_bytes());
        assert_ok(&ok);
        let mut bad = o.clone();
        bad[2 + pos..2 + pos + 4].copy_from_slice(&2_000_000_001u32.to_be_bytes());
        assert_field_err(&bad, "price (4)");
    }
}

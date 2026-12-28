//! Compare validated Lunary output with itch5 on all types and itchy on order flow.
#![forbid(unsafe_code)]
mod itch5_check;
#[path = "../../../src/bench/wire.rs"]
mod wire;

use itchy::{Body, CrossType, MessageStream, Side};
use lunary::{LowLatency, Message as M, ParseError, StreamError, expected_length};
use std::io::{self, Read};

fn side(s: Side) -> char {
    match s {
        Side::Buy => 'B',
        Side::Sell => 'S',
    }
}

// Restrict itchy to its common order/trade subset. Its decoder panics on
// unknown tags and its directory and participant rules differ by revision.
fn compare_order(actual: &M, frame: &[u8]) -> bool {
    let mut stream = MessageStream::from_reader(frame);
    let Some(Ok(other)) = stream.next() else {
        return false;
    };
    if stream.next().is_some()
        || other.tag != actual.msg_type()
        || other.stock_locate != actual.stock_locate()
        || other.timestamp != actual.timestamp()
        || other.tracking_number.to_be_bytes() != frame[5..7]
    {
        return false;
    }
    match (actual, other.body) {
        (M::AddOrder(m), Body::AddOrder(x)) => {
            x.mpid.is_none()
                && (
                    x.reference,
                    side(x.side),
                    x.shares,
                    x.stock.as_bytes(),
                    x.price.raw(),
                ) == (
                    m.order_reference_number,
                    m.buy_sell_indicator,
                    m.shares,
                    &m.stock[..],
                    m.price,
                )
        }
        (M::AddOrderWithMpid(m), Body::AddOrder(x)) => {
            x.mpid
                .as_ref()
                .is_some_and(|a| a.as_bytes() == m.attribution)
                && (
                    x.reference,
                    side(x.side),
                    x.shares,
                    x.stock.as_bytes(),
                    x.price.raw(),
                ) == (
                    m.order_reference_number,
                    m.buy_sell_indicator,
                    m.shares,
                    &m.stock[..],
                    m.price,
                )
        }
        (
            M::OrderCancel(m),
            Body::OrderCancelled {
                reference,
                cancelled,
            },
        ) => (reference, cancelled) == (m.order_reference_number, m.cancelled_shares),
        (M::OrderDelete(m), Body::DeleteOrder { reference }) => {
            reference == m.order_reference_number
        }
        (
            M::OrderExecuted(m),
            Body::OrderExecuted {
                reference,
                executed,
                match_number,
            },
        ) => {
            (reference, executed, match_number)
                == (m.order_reference_number, m.executed_shares, m.match_number)
        }
        (
            M::OrderExecutedWithPrice(m),
            Body::OrderExecutedWithPrice {
                reference,
                executed,
                match_number,
                printable,
                price,
            },
        ) => {
            (reference, executed, match_number, printable, price.raw())
                == (
                    m.order_reference_number,
                    m.executed_shares,
                    m.match_number,
                    m.printable == 'Y',
                    m.execution_price,
                )
        }
        (M::OrderReplace(m), Body::ReplaceOrder(x)) => {
            (x.old_reference, x.new_reference, x.shares, x.price.raw())
                == (
                    m.original_order_reference_number,
                    m.new_order_reference_number,
                    m.shares,
                    m.price,
                )
        }
        (M::Trade(m), Body::NonCrossTrade(x)) => {
            (
                x.reference,
                side(x.side),
                x.shares,
                x.stock.as_bytes(),
                x.price.raw(),
                x.match_number,
            ) == (
                m.order_reference_number,
                m.buy_sell_indicator,
                m.shares,
                &m.stock[..],
                m.price,
                m.match_number,
            )
        }
        (M::BrokenTrade(m), Body::BrokenTrade { match_number }) => match_number == m.match_number,
        (M::CrossTrade(m), Body::CrossTrade(x)) => {
            let code = match x.cross_type {
                CrossType::Opening => 'O',
                CrossType::Closing => 'C',
                CrossType::IpoOrHalted => 'H',
                _ => return false,
            };
            (
                x.shares,
                x.stock.as_bytes(),
                x.cross_price.raw(),
                x.match_number,
                code,
            ) == (
                m.shares,
                &m.stock[..],
                m.cross_price,
                m.match_number,
                m.cross_type,
            )
        }
        _ => false,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("missing input file")?;
    let mut file = std::fs::File::open(&path)?;
    let mut reference = io::BufReader::new(std::fs::File::open(path)?);
    let mut parser = LowLatency::new();
    let mut buf = vec![0; 64 * 1024];
    let mut orders = 0u64;
    let mut counts = [0u64; 256];
    let mut legacy = 0u64;
    let mut offset = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let mut tag = None;
        let result = parser.push(&buf[..n], |msg| {
            tag = Some(msg.msg_type());
            let actual = msg.to_owned();
            let mut raw = [0; 52];
            let frame = &mut raw[..actual.frame_len()];
            reference.read_exact(frame)?;
            if usize::from(u16::from_be_bytes([frame[0], frame[1]])) + 2 != frame.len() {
                return Err(ParseError::StateError {
                    reason: "wire length mismatch",
                });
            }
            if let Some(field) = wire::mismatch(&actual, &frame[2..]) {
                return Err(ParseError::InvalidField {field});
            }
            if !itch5_check::matches(&actual, frame) {
                return Err(ParseError::StateError {
                    reason: "itch5 mismatch",
                });
            }
            if b"AFECXDUPQB".contains(&actual.msg_type()) {
                if !compare_order(&actual, frame) {
                    return Err(ParseError::StateError {
                        reason: "itchy mismatch",
                    });
                }
                orders += 1;
            }
            if matches!(&actual, M::MarketParticipantPosition(p) if p.market_participant_state == 'E')
            {
                legacy += 1;
            }
            counts[actual.msg_type() as usize] += 1;
            offset += frame.len() as u64;
            tag = None;
            Ok(())
        });
        result.map_err(|e: StreamError| {
            let kind = tag.map_or_else(|| "unavailable".to_string(), |b| char::from(b).to_string());
            format!("{} (type {kind}, matched bytes {offset})", e)
        })?;
    }
    let progress = parser.finish().map_err(|e| e.to_string())?;
    assert_eq!(offset, progress.bytes);
    assert_eq!(counts.iter().sum::<u64>(), progress.messages);
    if progress.messages == 0 || reference.read(&mut [0])? != 0 {
        return Err("empty input or excess reference data".into());
    }
    println!("tag,body_bytes,itch5,itchy");
    for tag in 0u8..=255 {
        if let Some(len) = expected_length(tag) {
            let count = counts[tag as usize];
            let second = if b"AFECXDUPQB".contains(&tag) {
                count.to_string()
            } else {
                "N/A".to_string()
            };
            println!("{},{len},{count},{second}", char::from(tag));
        }
    }
    println!("historical participant state E: {legacy}");
    println!(
        "{} bytes, {} itch5 comparisons, {} itchy order/trade comparisons",
        progress.bytes, progress.messages, orders
    );
    Ok(())
}

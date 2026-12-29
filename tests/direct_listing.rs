use lunary::*;

#[test]
fn direct_listing_wire_layout() {
    let mut buf = b"\x00\x30O\0\x01\0\x02\0\0\0\0\0\x03TEST    Y".to_vec();
    for n in [80_000u32, 180_000, 100_000] {
        buf.extend(n.to_be_bytes());
    }
    buf.extend(0x0102_0304_0506_0708u64.to_be_bytes());
    for n in [90_000u32, 110_000] {
        buf.extend(n.to_be_bytes());
    }
    assert_eq!(buf.len(), 50);
    let expected = DirectListingMessage {
        stock_locate: 1,
        tracking_number: 2,
        timestamp: 3,
        stock: *b"TEST    ",
        open_eligibility_status: 'Y',
        minimum_allowable_price: 80_000,
        maximum_allowable_price: 180_000,
        near_execution_price: 100_000,
        near_execution_time: 0x0102_0304_0506_0708,
        lower_price_range_collar: 90_000,
        upper_price_range_collar: 110_000,
    };

    // Split at byte 49: incomplete at EOF, completes when byte 50 arrives.
    let mut partial = LowLatency::new();
    partial.push(&buf[..49], |_| Ok(())).unwrap();
    assert_eq!(partial.pending_bytes(), 49);
    assert!(partial.finish().unwrap_err().error.is_truncated());

    let mut live = LowLatency::new();
    let mut got = Vec::new();
    live.push(&buf[..49], |m| {
        got.push(m.to_owned());
        Ok(())
    })
    .unwrap();
    assert!(got.is_empty());
    live.push(&buf[49..], |m| {
        got.push(m.to_owned());
        Ok(())
    })
    .unwrap();
    live.finish().unwrap();
    assert_eq!(got, vec![Message::DirectListing(expected.clone())]);

    let decoded = MessageRef::decode(&buf[2..]).unwrap();
    assert_eq!(decoded.to_owned(), Message::DirectListing(expected.clone()));

    let mut scanned = Vec::new();
    scan(&buf, Validation::Compatible, |m| {
        scanned.push(m.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(scanned, vec![Message::DirectListing(expected)]);

    // Declared length 35 (old wrong length) must fail with LengthMismatch { expected: 48 }.
    buf[1] = 35;
    let mut bad = LowLatency::new();
    assert!(matches!(
        bad.push(&buf[..37], |_| Ok(())),
        Err(StreamError {
            offset: 0,
            error: ParseError::LengthMismatch { expected: 48, .. },
        })
    ));
}

#[test]
fn operational_halt_wire_layout() {
    let bytes = b"\0\x15h\0\x01\0\x02\0\0\0\0\0\x03TEST    QH";
    let MessageRef::OperationalHalt(msg) = MessageRef::decode(&bytes[2..]).unwrap() else {
        panic!("expected OperationalHalt");
    };
    assert_eq!(
        (
            msg.stock_str().unwrap(),
            msg.market_code,
            msg.operational_halt_action
        ),
        ("TEST", 'Q', 'H')
    );

    let mut live = LowLatency::new();
    let mut got = Vec::new();
    live.push(bytes, |m| {
        got.push(m.to_owned());
        Ok(())
    })
    .unwrap();
    live.finish().unwrap();
    assert_eq!(got, vec![Message::OperationalHalt(msg.to_owned())]);

    let mut scanned = Vec::new();
    scan(bytes, Validation::Compatible, |m| {
        scanned.push(m.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(scanned, got);
}

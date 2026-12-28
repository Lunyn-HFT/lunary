use lunary::*;

fn standard_fixture() -> Vec<u8> {
    let mut buf = Vec::new();
    for i in 0..1000u16 {
        buf.extend_from_slice(&[0, 12, b'S', 0, 0]);
        buf.extend_from_slice(&i.to_be_bytes());
        buf.extend_from_slice(&[0, 0, 0, 0, 1, 2, b'O']);
    }
    buf
}

#[test]
fn test_parser_count_and_order_consistency() {
    let buf = standard_fixture();
    let mut ll_msgs = Vec::new();
    let mut ll = LowLatency::new();
    ll.push(&buf, |m| {
        ll_msgs.push(m.to_owned());
        Ok(())
    })
    .unwrap();
    let ll_prog = ll.finish().unwrap();

    let mut scan_msgs = Vec::new();
    let scan_prog = scan(&buf, Validation::Compatible, |m| {
        scan_msgs.push(m.to_owned());
        Ok(())
    })
    .unwrap();

    assert_eq!(ll_prog.messages, 1000);
    assert_eq!(ll_prog, scan_prog);
    assert_eq!(ll_msgs, scan_msgs);
}

#[test]
fn test_invalid_utf8_stock() {
    let mut buf = vec![];
    buf.extend_from_slice(&39u16.to_be_bytes());
    buf.push(b'R');
    buf.extend_from_slice(&1u16.to_be_bytes());
    buf.extend_from_slice(&1u16.to_be_bytes());
    buf.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    buf.extend_from_slice(&[0xFF, 0xFE, 0xFD, 0xFC, 0x20, 0x20, 0x20, 0x20]);
    buf.push(b'Q');
    buf.push(b'N');
    buf.extend_from_slice(&1000u32.to_be_bytes());
    buf.push(b'Y');
    buf.push(b'A');
    buf.extend_from_slice(b"NY");
    buf.push(b'P');
    buf.push(b' ');
    buf.push(b' ');
    buf.push(b' ');
    buf.push(b' ');
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf.push(b'N');

    let MessageRef::StockDirectory(msg) = MessageRef::decode_raw(&buf[2..]).unwrap() else {
        panic!("expected StockDirectory");
    };
    assert!(msg.stock_str().is_err());
    assert!(msg.to_owned().stock_str().is_err());
    assert!(MessageRef::decode(&buf[2..]).is_err());
    assert!(scan(&buf, Validation::Compatible, |_| Ok(())).is_err());
}

#[test]
fn test_invalid_utf8_mpid() {
    let mut buf = vec![];
    buf.extend_from_slice(&26u16.to_be_bytes());
    buf.push(b'L');
    buf.extend_from_slice(&1u16.to_be_bytes());
    buf.extend_from_slice(&1u16.to_be_bytes());
    buf.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    buf.extend_from_slice(&[0xFF, 0xFE, 0xFD, 0xFC]);
    buf.extend_from_slice(b"AAAA    ");
    buf.push(b'Y');
    buf.push(b'N');
    buf.push(b'A');

    let MessageRef::MarketParticipantPosition(msg) = MessageRef::decode_raw(&buf[2..]).unwrap()
    else {
        panic!("expected MarketParticipantPosition");
    };
    assert!(msg.mpid_str().is_err());
    assert!(msg.to_owned().mpid_str().is_err());
    assert!(MessageRef::decode(&buf[2..]).is_err());
    assert!(scan(&buf, Validation::Compatible, |_| Ok(())).is_err());
}

#[test]
fn test_truncated_data_returns_error_without_panic() {
    let buf = standard_fixture();
    let mut saw_truncated = false;
    for truncate_at in [
        buf.len() * 10 / 100,
        buf.len() * 50 / 100,
        buf.len() * 90 / 100,
        buf.len() * 10 / 100 + 1,
        buf.len() * 50 / 100 + 5,
        buf.len() * 90 / 100 + 13,
    ] {
        let truncated = &buf[..truncate_at];

        let mut ll = LowLatency::new();
        let mut ll_count = 0usize;
        let ll_res = ll
            .push(truncated, |_| {
                ll_count += 1;
                Ok(())
            })
            .and_then(|()| ll.finish());

        let mut scan_count = 0usize;
        let scan_res = scan(truncated, Validation::Compatible, |_| {
            scan_count += 1;
            Ok(())
        });

        assert_eq!(ll_count, scan_count);
        assert_eq!(ll_res, scan_res);
        assert_eq!(ll_count, truncate_at / 14);
        if truncate_at.is_multiple_of(14) {
            assert!(ll_res.is_ok());
        } else {
            assert!(ll_res.unwrap_err().error.is_truncated());
            saw_truncated = true;
        }
    }
    assert!(saw_truncated);
}

#[test]
fn test_corrupted_message_types_stop_at_first_error_without_panic() {
    let mut buf = standard_fixture();
    // Corrupt the 11th message (index 10, byte offset 140).
    buf[10 * 14 + 2] = 0xFF;

    let mut ll = LowLatency::new();
    let mut ll_count = 0usize;
    let ll_res = ll
        .push(&buf, |_| {
            ll_count += 1;
            Ok(())
        })
        .and_then(|()| ll.finish());

    let mut scan_count = 0usize;
    let scan_res = scan(&buf, Validation::Compatible, |_| {
        scan_count += 1;
        Ok(())
    });

    assert_eq!(ll_count, 10);
    assert_eq!(scan_count, 10);
    assert_eq!(
        ll_res,
        Err(StreamError {
            offset: 140,
            error: ParseError::InvalidMessageType(0xFF),
        })
    );
    assert_eq!(scan_res, ll_res);
}

#[test]
fn test_odd_chunk_streaming_no_data_loss() {
    let mut data = Vec::new();
    for i in 0..50u64 {
        data.extend_from_slice(&36u16.to_be_bytes());
        data.push(b'A');
        data.extend_from_slice(&1u16.to_be_bytes()); // stock_locate
        data.extend_from_slice(&2u16.to_be_bytes()); // tracking_number
        data.extend_from_slice(&[0, 0, 0, 0, 0, 1]); // timestamp
        data.extend_from_slice(&i.to_be_bytes()); // order_reference_number
        data.push(b'B');
        data.extend_from_slice(&100u32.to_be_bytes());
        data.extend_from_slice(b"AAPL    ");
        data.extend_from_slice(&150_0000u32.to_be_bytes());
    }

    let mut parser = LowLatency::new();
    let mut parsed = Vec::new();
    for chunk in data.chunks(71) {
        parser
            .push(chunk, |m| {
                parsed.push(m.to_owned());
                Ok(())
            })
            .unwrap();
    }
    let progress = parser.finish().unwrap();
    assert_eq!(progress.messages, 50);
    assert_eq!(progress.bytes, data.len() as u64);
    assert_eq!(parsed.len(), 50);

    let mut scanned = Vec::new();
    scan(&data, Validation::Compatible, |m| {
        scanned.push(m.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(scanned, parsed);
}

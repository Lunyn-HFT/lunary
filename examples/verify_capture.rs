//! Verify one ordered, explicitly filtered MoldUDP64 downstream flow exported by
//! TShark. See docs/verification/README.md for the field selection and checkpoint contract.
#![forbid(unsafe_code)]
use lunary::moldudp64::{Packet, Session};
use std::io::{self, BufRead, Read};
use std::process::ExitCode;

const MAX_ROW: usize = 3 * 65535 + 64;

fn packet(row: &str, bytes: &mut Vec<u8>) -> Result<u64, String> {
    let mut fields = row.trim_end_matches(['\n', '\r']).split('\t');
    let mut next = || fields.next().ok_or("missing field");
    let number = next()?.parse::<u64>().map_err(|_| "invalid frame number")?;
    let udp_len = next()?.parse::<u16>().map_err(|_| "invalid UDP length")?;
    let payload = next()?;
    if fields.next().is_some() || !payload.is_ascii() {
        return Err("expected frame.number, udp.length, udp.payload".into());
    }
    bytes.clear();
    let step = if payload.as_bytes().get(2) == Some(&b':') {
        3
    } else {
        2
    };
    if payload.len() < 2 || (payload.len() - 2) % step != 0 {
        return Err("incomplete hex byte".into());
    }
    for (i, pair) in payload.as_bytes().chunks(step).enumerate() {
        if pair.len() == 3 && pair[2] != b':' {
            return Err("bad byte separator".into());
        }
        let pair = &payload[i * step..i * step + 2];
        if !pair.as_bytes().iter().all(u8::is_ascii_hexdigit) {
            return Err("invalid UDP payload hex".into());
        }
        bytes.push(u8::from_str_radix(pair, 16).map_err(|_| "invalid hex")?);
    }
    if bytes.len() + 8 != usize::from(udp_len) {
        return Err(format!("frame {number}: UDP length mismatch"));
    }
    Ok(number)
}

fn verify(
    mut input: impl BufRead,
    mut session: Session,
    require_end: bool,
) -> Result<String, String> {
    let mut line = String::new();
    let mut bytes = Vec::new();
    let mut last = 0;
    let mut frames = 0u64;
    let mut heartbeats = 0u64;
    let mut messages = 0u64;
    loop {
        line.clear();
        let n = input
            .by_ref()
            .take(MAX_ROW as u64 + 1)
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if n > MAX_ROW {
            return Err("row exceeds a full UDP datagram".into());
        }
        let number = packet(&line, &mut bytes).map_err(|e| format!("row {}: {e}", frames + 1))?;
        if number <= last {
            return Err(format!(
                "frame {number}: capture frame numbers must increase"
            ));
        }
        let p = session
            .accept(&bytes)
            .map_err(|e| format!("frame {number}, expected {}: {e}", session.next_sequence()))?;
        match p {
            Packet::Data { count, .. } => messages += u64::from(count),
            Packet::Heartbeat => heartbeats += 1,
            Packet::End => {}
        }
        last = number;
        frames += 1;
    }
    if frames == 0 {
        return Err("no captured packets".into());
    }
    if require_end && !session.is_closed() {
        return Err(format!(
            "missing end of session at sequence {}",
            session.next_sequence()
        ));
    }
    Ok(format!(
        "packets={frames} messages={messages} heartbeats={heartbeats} next={} end_marker={}",
        session.next_sequence(),
        session.is_closed()
    ))
}

fn parse_start(
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Option<([u8; 10], u64, bool)> {
    let id = args.next()?;
    let id = id.to_str()?;
    let seq = args.next()?.to_str()?.parse().ok()?;
    let require_end = match args.next() {
        None => false,
        Some(arg) if arg == "--require-end" => true,
        _ => return None,
    };
    if !id.is_ascii() || args.next().is_some() {
        return None;
    }
    Some((id.as_bytes().try_into().ok()?, seq, require_end))
}

fn main() -> ExitCode {
    let Some((id, seq, require_end)) = parse_start(std::env::args_os().skip(1)) else {
        eprintln!(
            "usage: verify_capture TEN_BYTE_SESSION NEXT_SEQUENCE [--require-end] < packets.tsv"
        );
        return ExitCode::FAILURE;
    };
    match verify(io::stdin().lock(), Session::new(id, seq), require_end) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HEART: &str = "1\t28\t3031323334353637383900000000000000010000\n";
    const DATA: &str = "3\t42\t30:31:32:33:34:35:36:37:38:39:00:00:00:00:00:00:00:01:00:01:00:0c:53:00:00:00:00:00:00:00:00:00:00:4f\n";
    fn run(s: &str) -> Result<String, String> {
        verify(s.as_bytes(), Session::new(*b"0123456789", 1), false)
    }
    #[cfg(unix)]
    #[test]
    fn non_utf8_arguments_are_rejected() {
        use std::os::unix::ffi::OsStringExt;
        let bad = std::ffi::OsString::from_vec(b"123456789\xff".to_vec());
        assert_eq!(parse_start([bad.clone(), "1".into()].into_iter()), None);
        assert_eq!(parse_start(["0123456789".into(), bad].into_iter()), None);
    }

    #[test]
    fn datagrams_keep_boundaries() {
        let input = format!("{HEART}{DATA}4\t28\t303132333435363738390000000000000002ffff\n");
        assert_eq!(
            run(&input).unwrap(),
            "packets=3 messages=1 heartbeats=1 next=2 end_marker=true"
        );
        assert!(run(DATA).unwrap().contains("end_marker=false"));
        assert!(
            run(&format!("{DATA}{}", DATA.replacen("3\t", "4\t", 1)))
                .unwrap_err()
                .contains("repeated range")
        );
    }
    #[test]
    fn invalid_exports_fail_closed() {
        for bad in [
            String::new(),
            HEART.replace("28", "29"),
            HEART.replace("30", "zz"),
            DATA.replace("30:31", "30:3+"),
            HEART.repeat(2),
            HEART.replace("00010000", "00020000"),
            "a".repeat(MAX_ROW + 1),
        ] {
            assert!(run(&bad).is_err());
        }
    }
}

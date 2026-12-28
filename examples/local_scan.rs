//! Count type A orders in an uncompressed ITCH file.
//! Usage: cargo run --release --example local_scan -- FILE [--preload]
#![forbid(unsafe_code)]
use lunary::{LowLatency, MessageRef, Validation, scan};
use std::{
    env,
    fs::{self, File},
    io::{BufRead, BufReader, ErrorKind},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let usage = "usage: local_scan FILE [--preload]";
    let path = args.next().ok_or(usage)?;
    let preload = match (args.next(), args.next()) {
        (None, None) => false,
        (Some(arg), None) if arg == "--preload" => true,
        _ => return Err(usage.into()),
    };

    let mut adds = 0u64;
    let mut shares = 0u128;
    let mut count = |record: MessageRef<'_>| {
        if let MessageRef::AddOrder(order) = record {
            adds += 1;
            shares += u128::from(order.shares);
        }
        Ok(())
    };

    let progress = if preload {
        let data = fs::read(path)?;
        scan(&data, Validation::Compatible, count)?
    } else {
        let mut reader = BufReader::with_capacity(256 * 1024, File::open(path)?);
        let mut stream = LowLatency::new();
        loop {
            let data = match reader.fill_buf() {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                result => result?,
            };
            if data.is_empty() {
                break;
            }
            stream.push(data, &mut count)?;
            let n = data.len();
            reader.consume(n);
        }
        stream.finish()?
    };
    println!(
        "messages={} bytes={} A_orders={adds} A_shares={shares}",
        progress.messages, progress.bytes
    );
    Ok(())
}

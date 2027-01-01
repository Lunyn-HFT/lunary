//! Count type A orders in an uncompressed ITCH file.
//! Usage: cargo run --release --example local_scan -- FILE [--preload]
#![forbid(unsafe_code)]
use lunary::{MessageRef, Validation, scan, try_read};
use std::{
    env,
    fs::{self, File},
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
    let count = |record: MessageRef<'_>| {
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
        try_read(File::open(path)?, Validation::Compatible, count)?
    };
    println!(
        "messages={} bytes={} A_orders={adds} A_shares={shares}",
        progress.messages, progress.bytes
    );
    Ok(())
}

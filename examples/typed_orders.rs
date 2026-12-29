//! Read trading actions and both Add Order formats from the bundled sample.
#![forbid(unsafe_code)]
use lunary::{MessageRef, Price4, Side, StreamError, Validation, scan};

fn print_order(stock: &str, side: Side, shares: u32, price: Price4) {
    // Keep the price typed until display. Price (4) has four implied decimals.
    let raw = price.raw();
    println!(
        "{stock} {side:?} {shares} at {}.{:04}",
        raw / 10_000,
        raw % 10_000
    );
}

fn main() -> Result<(), StreamError> {
    let sample = include_bytes!("../tests/data/mixed.itch");
    scan(sample, Validation::Compatible, |message| {
        match message {
            MessageRef::StockTradingAction(m) => println!("{} {:?}", m.stock_str()?, m.state()?),
            MessageRef::AddOrder(m) => {
                print_order(m.stock_str()?, m.side()?, m.shares, m.price4()?)
            }
            MessageRef::AddOrderWithMpid(m) => {
                print_order(m.stock_str()?, m.side()?, m.shares, m.price4()?)
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(())
}

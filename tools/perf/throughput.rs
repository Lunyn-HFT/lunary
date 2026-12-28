//! One full pass of a preloaded sample. Invoked by throughput.sh on both trees.
#![forbid(unsafe_code)]
#[path = "../../src/bench/wire.rs"]
mod wire;
use lunary::{LowLatency, Message, MessageRef, Progress, Replay};
use std::{hint::black_box, time::Instant};

fn stream(data: &[u8], chunk: usize, mut emit: impl FnMut(MessageRef<'_>)) -> Progress {
    let mut parser = LowLatency::new();
    for part in data.chunks(chunk) {
        parser
            .push(part, |m| {
                emit(m);
                Ok(())
            })
            .unwrap();
    }
    parser.finish().unwrap()
}

fn pass(data: &[u8], mode: &str, chunk: usize, mut sink: impl FnMut(Message)) -> Progress {
    match mode {
        "replay" => Replay::new(3)
            .unwrap()
            .run(data, |m| {
                sink(m);
                Ok(())
            })
            .unwrap(),
        "borrowed" => stream(data, chunk, |m| {
            black_box(m);
        }),
        "owned" => stream(data, chunk, |m| sink(m.to_owned())),
        _ => panic!("unknown mode"),
    }
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    let input = std::fs::read(args.next().unwrap()).unwrap();
    let mode = args.next().unwrap().into_string().unwrap();
    let chunk = args.next().unwrap().to_str().unwrap().parse().unwrap();
    assert!(!input.is_empty() && chunk > 0);
    // Compare the exact typed sequence outside the timed pass. Borrowed
    // callbacks materialize owned values only for this wire comparison.
    let mut remaining = &input[..];
    let expected = pass(
        &input,
        if mode == "borrowed" { "owned" } else { &mode },
        chunk,
        |m| {
            let (frame, rest) = remaining.split_at(m.frame_len());
            assert_eq!(
                u16::from_be_bytes([frame[0], frame[1]]) as usize,
                frame.len() - 2
            );
            assert_eq!(wire::mismatch(&m, &frame[2..]), None);
            remaining = rest;
        },
    );
    assert!(remaining.is_empty() && expected.messages > 0);
    assert_eq!(expected.bytes, input.len() as u64);
    let consume = |m| {
        black_box(m);
    };
    for _ in 0..2 {
        assert_eq!(pass(&input, &mode, chunk, consume), expected);
    }
    let start = Instant::now();
    let actual = pass(&input, &mode, chunk, consume);
    let ns = start.elapsed().as_nanos();
    assert_eq!(actual, expected);
    println!("{},{},{}", actual.bytes, actual.messages, ns);
}

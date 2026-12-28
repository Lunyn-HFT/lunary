//! Keep trusted archive workloads out of the validated benchmark driver.
use super::{BenchResult, CliArgs, black_box, open_regular, print_results, summarize};
use lunary::trusted::{Frame, Message, scan_prefix};
use std::{io::Read, time::Instant};

// Consume each field in wire order, including padding in fixed-width strings.
macro_rules! value {
    ($v:expr, bytes($n:literal)) => {
        $v.iter().fold(0u64, |n, &b| n << 8 | u64::from(b))
    };
    ($v:expr, $kind:ident) => {
        u64::from($v)
    };
}
macro_rules! layouts {
    ($($tag:literal, $len:literal, $variant:ident, $owned:ident, $view:ident {
        $($name:ident: $ty:ident $(($n:literal))?),* $(,)?
    })+) => {
        #[inline(always)]
        fn all_fields(frame: Frame<'_>) -> u64 {
            match frame.message() {
                $(Message::$variant(m) => {
                    let mut hash = $tag as u64;
                    hash = hash.rotate_left(7) ^ u64::from(m.stock_locate());
                    hash = hash.rotate_left(7) ^ u64::from(m.tracking_number());
                    hash = hash.rotate_left(7) ^ m.timestamp();
                    $(hash = hash.rotate_left(7) ^ value!(m.$name(), $ty $(($n))?);)*
                    hash
                }),+
            }
        }
    }
}
include!("../layouts.rs");

fn pass(
    mut file: impl Read,
    buf: &mut [u8],
    extract: impl Fn(Frame<'_>) -> u64,
) -> BenchResult<(u64, u64)> {
    let mut count = 0;
    let mut digest = 0u64;
    let mut left = 0;
    loop {
        let n = match file.read(&mut buf[left..]) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        };
        if n == 0 {
            if left != 0 || count == 0 {
                return Err("expected a nonempty complete archive".into());
            }
            return Ok((count, digest));
        }
        let used = left + n;
        left = scan_prefix(&buf[..used], |frame| {
            count += 1;
            digest = digest.rotate_left(11).wrapping_add(extract(frame));
        })
        .len();
        buf.copy_within(used - left..used, 0);
    }
}

pub(super) fn run(args: &CliArgs) -> BenchResult<()> {
    let mut buf = vec![0; 1024 * 1024];
    let mut times = Vec::new();
    let mut result = None;
    for i in 0..args.warmup_iterations + args.iterations {
        let start = Instant::now();
        let (file, id) = open_regular(&args.path)?;
        let (count, digest) = if args.selective {
            pass(file, &mut buf, |frame| frame.timestamp())?
        } else {
            pass(file, &mut buf, all_fields)?
        };
        black_box(digest);
        let ms = start.elapsed().as_secs_f64() * 1000.;
        if i >= args.warmup_iterations {
            times.push(ms);
        }
        // One comparison per pass keeps multi-run summaries meaningful.
        let observed = (count, digest, id.size);
        if *result.get_or_insert(observed) != observed {
            return Err("archive results changed between passes".into());
        }
    }
    let (count, digest, bytes) = result.unwrap();
    let name = if args.selective {
        "trusted-timestamp"
    } else {
        "trusted"
    };
    eprintln!("Trusted input only. No validation. Field checksum {digest:016x}");
    print_results(&[summarize(name, count, &mut times)], args, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn interrupted_read_preserves_pending_frame_and_digest() {
        struct InterruptedOnce<'a> {
            rest: &'a [u8],
            calls: usize,
        }
        impl Read for InterruptedOnce<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.calls += 1;
                match self.calls {
                    // Deliver one event and the first length byte of the next.
                    1 => self.rest.read(&mut buf[..15]),
                    2 => Err(io::ErrorKind::Interrupted.into()),
                    _ => self.rest.read(buf),
                }
            }
        }

        let events = b"\0\x0cS\0\0\0\x01\0\0\0\0\0\x01O".repeat(2);
        let reader = InterruptedOnce {
            rest: &events,
            calls: 0,
        };
        let mut buf = [0; 64];
        let expected = pass(events.as_slice(), &mut buf, all_fields).unwrap();
        assert_eq!(expected.0, 2);
        assert_eq!(pass(reader, &mut buf, all_fields).unwrap(), expected);
    }
}

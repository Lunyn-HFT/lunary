//! Proves three properties simultaneously:
//! 1. Downstream crates can define their own `#[global_allocator]` even when
//!    building `lunary` with `--all-features`.
//! 2. `LowLatency`, `scan` and `trusted::scan` perform zero heap allocations while decoding.
//! 3. `Replay` performs strictly `< 0.01` heap allocations per message (even
//!    with a 14-byte-at-a-time fragmented reader) and keeps peak live heap
//!    memory bounded independent of input size.
use lunary::{LowLatency, Replay};
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{self, Read};
use std::sync::atomic::{AtomicUsize, Ordering};

struct CountingAlloc;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);

#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        let live = LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK_LIVE_BYTES.fetch_max(live, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

struct ShortReader<'a> {
    data: &'a [u8],
    step: usize,
}

impl Read for ShortReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.data.len().min(buf.len()).min(self.step);
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

fn measure_replay(reader: impl Read, expected_msgs: u64) -> (usize, usize) {
    let base_live = LIVE_BYTES.load(Ordering::SeqCst);
    PEAK_LIVE_BYTES.store(base_live, Ordering::SeqCst);
    let before = ALLOCS.load(Ordering::SeqCst);
    let mut seen = 0u64;
    let progress = Replay::new(3)
        .unwrap()
        .run(reader, |m| {
            seen += u64::from(m.msg_type() != 0);
            Ok(())
        })
        .unwrap();
    let allocs = ALLOCS.load(Ordering::SeqCst) - before;
    let peak_delta = PEAK_LIVE_BYTES
        .load(Ordering::SeqCst)
        .saturating_sub(base_live);
    assert_eq!(seen, expected_msgs);
    assert_eq!(progress.messages, expected_msgs);
    (allocs, peak_delta)
}

#[test]
fn low_latency_zero_allocs_and_replay_strict_ratio_and_peak_memory() {
    let fixture = include_bytes!("data/mixed.itch");
    let small = fixture.repeat(500); // 11,500 messages (370 KB)
    let large = fixture.repeat(5_000); // 115,000 messages (3.7 MB)

    // 1. LowLatency: zero heap allocations on fragmented 13-byte chunks.
    let before = ALLOCS.load(Ordering::SeqCst);
    let mut parser = LowLatency::new();
    let mut count = 0u64;
    for chunk in small.chunks(13) {
        parser
            .push(chunk, |msg| {
                count += u64::from(msg.msg_type() != 0);
                Ok(())
            })
            .unwrap();
    }
    let progress = parser.finish().unwrap();
    let ll_allocs = ALLOCS.load(Ordering::SeqCst) - before;
    assert_eq!(count, 11_500);
    assert_eq!(progress.messages, 11_500);
    assert_eq!(ll_allocs, 0, "LowLatency must not heap-allocate");

    let before = ALLOCS.load(Ordering::SeqCst);
    let mut scanned = 0;
    let result = lunary::scan(&small, lunary::Validation::Compatible, |msg| {
        scanned += u64::from(msg.msg_type() != 0);
        Ok(())
    })
    .unwrap();
    assert_eq!(ALLOCS.load(Ordering::SeqCst), before, "scan allocated");
    assert_eq!(result, progress);
    assert_eq!(scanned, count);

    let before = ALLOCS.load(Ordering::SeqCst);
    let mut borrowed = 0;
    lunary::trusted::scan(&small, |frame| {
        std::hint::black_box(frame.message());
        borrowed += 1;
    });
    assert_eq!(ALLOCS.load(Ordering::SeqCst), before, "trusted allocated");
    assert_eq!(borrowed, count);

    // 2. Replay contiguous: enforce strictly < 0.01 allocations/message and < 6 MiB peak heap.
    let max_peak_heap = 6 * 1024 * 1024;
    let (allocs_small, peak_small) = measure_replay(small.as_slice(), 11_500);
    assert!(
        allocs_small * 100 < 11_500,
        "11.5k contiguous replay exceeded 0.01 allocs/msg: {allocs_small}"
    );
    assert!(
        peak_small < max_peak_heap,
        "11.5k peak heap {peak_small} >= {max_peak_heap}"
    );

    let (allocs_large, peak_large) = measure_replay(large.as_slice(), 115_000);
    assert!(
        allocs_large * 100 < 115_000,
        "115k contiguous replay exceeded 0.01 allocs/msg: {allocs_large}"
    );
    assert!(
        peak_large < max_peak_heap,
        "115k peak heap {peak_large} >= {max_peak_heap}"
    );

    // 3. Replay 14-byte fragmented reader: short reads must batch into bounded 64 KiB slots
    // rather than allocating one job/channel per frame.
    let (allocs_frag, peak_frag) = measure_replay(
        ShortReader {
            data: &large,
            step: 14,
        },
        115_000,
    );
    assert!(
        allocs_frag * 100 < 115_000,
        "115k 14-byte fragmented replay exceeded 0.01 allocs/msg: {allocs_frag}"
    );
    assert!(
        peak_frag < max_peak_heap,
        "115k fragmented peak heap {peak_frag} >= {max_peak_heap}"
    );
}

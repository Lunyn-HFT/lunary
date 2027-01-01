//! A downstream global allocator works even with all features enabled.
//! The three parsing paths must allocate nothing during decoding.
use lunary::LowLatency;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct CountingAlloc;

// The test harness can allocate on another thread while decoding.
thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.set(ALLOCS.get().wrapping_add(1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[test]
fn all_decoders_are_allocation_free() {
    let fixture = include_bytes!("data/mixed.itch");
    let small = fixture.repeat(500); // 11,500 messages (370 KB)

    // Fragmented input also exercises the streaming scratch buffer.
    let before = ALLOCS.get();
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
    let ll_allocs = ALLOCS.get() - before;
    assert_eq!(count, 11_500);
    assert_eq!(progress.messages, 11_500);
    assert_eq!(ll_allocs, 0, "LowLatency must not heap-allocate");

    let before = ALLOCS.get();
    let mut scanned = 0;
    let result = lunary::scan(&small, lunary::Validation::Compatible, |msg| {
        scanned += u64::from(msg.msg_type() != 0);
        Ok(())
    })
    .unwrap();
    assert_eq!(ALLOCS.get(), before, "scan allocated");
    assert_eq!(result, progress);
    assert_eq!(scanned, count);

    let before = ALLOCS.get();
    let policy = lunary::Validation::AllowUnknownReasons;
    let mut live = LowLatency::with_validation(policy);
    live.try_push(&small, |_| Ok::<_, ()>(())).unwrap();
    let scanned = lunary::try_scan(&small, policy, |_| Ok::<_, ()>(())).unwrap();
    assert_eq!(ALLOCS.get(), before, "fallible delivery allocated");
    assert_eq!(live.finish().unwrap(), progress);
    assert_eq!(scanned, progress);

    let before = ALLOCS.get();
    // Reading a file may allocate one bounded buffer, never one per frame.
    let read = lunary::try_read(small.as_slice(), policy, |_| Ok::<_, ()>(())).unwrap();
    assert!(ALLOCS.get() - before <= 1);
    assert_eq!(read, progress);

    let before = ALLOCS.get();
    let mut borrowed = 0;
    lunary::trusted::scan(&small, |frame| {
        std::hint::black_box(frame.message());
        borrowed += 1;
    });
    assert_eq!(ALLOCS.get(), before, "trusted allocated");
    assert_eq!(borrowed, count);
}

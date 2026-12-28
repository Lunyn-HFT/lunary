//! Bounded FIFO worker pool for ordered replay. Assign jobs round-robin and
//! consume replies in that same order. Each worker has a single producer
//! and enough reply capacity for all its outstanding jobs.
use crate::{Message, ParseError, Result, StreamError, Validation, scan};
use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
};

pub(crate) const MAX_WORKERS: usize = 32;
const MAX_JOBS: usize = 8192;
const MAX_INPUT: usize = 8 * 1024 * 1024;

#[derive(Debug, Default)]
pub(crate) struct Batch {
    pub messages: Vec<Message>,
    pub error: Option<StreamError>,
}

#[derive(Default)]
pub(crate) struct Slot {
    pub input: Vec<u8>,
    pub len: usize,
    pub batch: Batch,
}

impl Slot {
    fn decode(&mut self, policy: Validation) {
        self.batch.error = scan(&self.input[..self.len], policy, |msg| {
            self.batch.messages.push(msg.to_owned());
            Ok(())
        })
        .err();
    }
}

pub(crate) struct Pool {
    senders: Vec<SyncSender<Slot>>,
    replies: Vec<Receiver<Slot>>,
    workers: Vec<JoinHandle<()>>,
    sizes: VecDeque<usize>,
    next: usize,
    cancelled: Arc<AtomicBool>,
    bytes: usize,
    capacity: usize,
}

fn failed() -> ParseError {
    ParseError::StateError {
        reason: "worker exited without a reply",
    }
}

impl Pool {
    pub(crate) fn new(workers: usize, capacity: usize, policy: Validation) -> Result<Self> {
        Self::start_with(
            workers,
            capacity,
            move |slot| slot.decode(policy),
            |f| thread::Builder::new().spawn(f),
        )
    }

    fn start_with(
        workers: usize,
        capacity: usize,
        decode: impl Fn(&mut Slot) + Clone + Send + 'static,
        mut spawn: impl FnMut(Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>>,
    ) -> Result<Self> {
        if !(1..=MAX_WORKERS).contains(&workers) || !(1..=MAX_JOBS).contains(&capacity) {
            return Err(ParseError::InvalidArgument(format!(
                "expected 1..={MAX_WORKERS} workers and 1..={MAX_JOBS} jobs"
            )));
        }
        // Outstanding jobs are a contiguous part of the round-robin sequence.
        // No worker can hold more than this many even when the caller stops.
        let depth = capacity.div_ceil(workers);
        let cancelled = Arc::new(AtomicBool::new(false));
        // Construct before spawning so Drop joins already-started workers on partial failure.
        let mut pool = Self {
            senders: Vec::with_capacity(workers),
            next: 0,
            workers: Vec::with_capacity(workers),
            replies: Vec::with_capacity(workers),
            sizes: VecDeque::with_capacity(capacity),
            cancelled: cancelled.clone(),
            bytes: 0,
            capacity,
        };
        for _ in 0..workers {
            let (tx, rx) = mpsc::sync_channel::<Slot>(depth);
            let (reply, out) = mpsc::sync_channel(depth);
            pool.senders.push(tx);
            pool.replies.push(out);
            let decode = decode.clone();
            let cancelled = cancelled.clone();
            let task = Box::new(move || {
                while let Ok(mut slot) = rx.recv() {
                    if cancelled.load(Ordering::Relaxed) {
                        break;
                    }
                    decode(&mut slot);
                    if reply.send(slot).is_err() {
                        break;
                    }
                }
            });
            pool.workers.push(spawn(task)?);
        }
        Ok(pool)
    }

    pub(crate) fn outstanding(&self) -> usize {
        self.sizes.len()
    }

    pub(crate) fn enqueue(&mut self, slot: Slot) -> Result<()> {
        let size = slot.len;
        if self.sizes.len() >= self.capacity {
            return Err(ParseError::StateError {
                reason: "worker queue full",
            });
        }
        if size > MAX_INPUT - self.bytes {
            return Err(ParseError::StateError {
                reason: "worker input budget exceeded",
            });
        }
        let worker = (self.next + self.sizes.len()) % self.replies.len();
        let tx = self.senders.get(worker).ok_or_else(failed)?;
        // A disconnected worker lost an earlier job. Report that failure
        // through receive(), after draining all older replies in order.
        let _ = tx.send(slot);
        self.sizes.push_back(size);
        self.bytes += size;
        Ok(())
    }

    pub(crate) fn receive(&mut self) -> Result<Slot> {
        let size = self.sizes.pop_front().ok_or(ParseError::StateError {
            reason: "no outstanding job",
        })?;
        let slot = self.replies[self.next].recv().ok();
        self.next = (self.next + 1) % self.replies.len();
        self.bytes -= size;
        slot.ok_or_else(failed)
    }

    pub(crate) fn join(&mut self) -> Result<()> {
        self.senders.clear();
        let mut result = Ok(());
        for worker in self.workers.drain(..) {
            if worker.join().is_err() {
                result = Err(failed());
            }
        }
        result
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.replies.clear();
        let _ = self.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Barrier, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    fn slot_for(bytes: Vec<u8>) -> Slot {
        let len = bytes.len();
        Slot {
            input: bytes,
            len,
            batch: Batch::default(),
        }
    }

    fn event(id: u16) -> Vec<u8> {
        let mut data = b"\0\x0cS\0\0\0\0\0\0\0\0\0\x01O".to_vec();
        data[5..7].copy_from_slice(&id.to_be_bytes());
        data
    }

    #[test]
    fn out_of_order_completion_delivers_in_submission_order() {
        let barrier = Arc::new(Barrier::new(2));
        let done_order = Arc::new(Mutex::new(Vec::new()));
        let b = barrier.clone();
        let order = done_order.clone();
        let mut pool = Pool::start_with(
            2,
            4,
            move |slot| {
                let id = u16::from_be_bytes([slot.input[5], slot.input[6]]);
                if id == 1 {
                    b.wait();
                    slot.decode(Validation::Compatible);
                    order.lock().unwrap().push(1);
                } else {
                    slot.decode(Validation::Compatible);
                    order.lock().unwrap().push(2);
                    b.wait();
                }
            },
            |f| thread::Builder::new().spawn(f),
        )
        .unwrap();

        pool.enqueue(slot_for(event(1))).unwrap();
        pool.enqueue(slot_for(event(2))).unwrap();
        let first = pool.receive().unwrap();
        let second = pool.receive().unwrap();
        assert_eq!(first.batch.error, None);
        assert_eq!(second.batch.error, None);
        assert!(matches!(
            first.batch.messages.as_slice(),
            [Message::SystemEvent(m)] if m.tracking_number == 1
        ));
        assert!(matches!(
            second.batch.messages.as_slice(),
            [Message::SystemEvent(m)] if m.tracking_number == 2
        ));
        assert_eq!(*done_order.lock().unwrap(), vec![2, 1]);
        pool.join().unwrap();
    }

    #[test]
    fn early_drop_cancels_queued_jobs_and_joins_workers() {
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let decoded = Arc::new(AtomicUsize::new(0));
        let e = entered.clone();
        let r = release.clone();
        let d = decoded.clone();

        let mut pool = Pool::start_with(
            1,
            16,
            move |slot| {
                if d.fetch_add(1, Ordering::SeqCst) == 0 {
                    e.wait();
                    r.wait();
                }
                slot.decode(Validation::Compatible);
            },
            |f| thread::Builder::new().spawn(f),
        )
        .unwrap();

        for id in 0..10 {
            pool.enqueue(slot_for(event(id))).unwrap();
        }
        entered.wait();
        let cancelled = pool.cancelled.clone();
        let releaser = thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !cancelled.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
                thread::yield_now();
            }
            let signalled = cancelled.load(Ordering::Relaxed);
            release.wait();
            assert!(signalled, "drop did not signal worker cancellation");
        });
        drop(pool);
        releaser.join().unwrap();
        assert_eq!(decoded.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn uneven_queue_depth_wraps_and_can_join_before_draining() {
        let mut pool = Pool::new(3, 5, Validation::Compatible).unwrap();
        for id in 0..5 {
            pool.enqueue(slot_for(event(id))).unwrap();
        }
        for id in 0..12 {
            let slot = pool.receive().unwrap();
            assert!(matches!(
                slot.batch.messages.as_slice(),
                [Message::SystemEvent(m)] if m.tracking_number == id
            ));
            pool.enqueue(slot_for(event(id + 5))).unwrap();
        }
        assert_eq!(pool.outstanding(), 5);
        pool.join().unwrap();
        for id in 12..17 {
            let slot = pool.receive().unwrap();
            assert!(matches!(
                slot.batch.messages.as_slice(),
                [Message::SystemEvent(m)] if m.tracking_number == id
            ));
        }
        assert_eq!(pool.outstanding(), 0);
    }

    #[test]
    fn worker_panic_surfaces_clean_error_and_joins_other_workers() {
        let mut pool = Pool::start_with(
            2,
            4,
            |slot| {
                let id = u16::from_be_bytes([slot.input[5], slot.input[6]]);
                if id == 2 {
                    panic!("simulated worker panic");
                }
                slot.decode(Validation::Compatible);
            },
            |f| thread::Builder::new().spawn(f),
        )
        .unwrap();

        pool.enqueue(slot_for(event(1))).unwrap();
        pool.enqueue(slot_for(event(2))).unwrap();
        // The failed worker can already be disconnected when its next job
        // is submitted. Its missing reply must not hide the first result.
        pool.enqueue(slot_for(event(3))).unwrap();
        pool.enqueue(slot_for(event(4))).unwrap();
        let first = pool.receive().unwrap();
        assert_eq!(first.batch.messages.len(), 1);
        assert_eq!(pool.receive().err(), Some(failed()));
        assert_eq!(pool.join(), Err(failed()));
    }

    #[test]
    fn partial_startup_failure_joins_spawned_workers_cleanly() {
        let started = Arc::new(AtomicUsize::new(0));
        let exited = Arc::new(AtomicUsize::new(0));
        let mut attempts = 0usize;
        let decode = |slot: &mut Slot| slot.decode(Validation::Compatible);
        let result = Pool::start_with(4, 8, decode, |task| {
            attempts += 1;
            if attempts == 3 {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "resource temporarily unavailable",
                ));
            }
            let s = started.clone();
            let e = exited.clone();
            thread::Builder::new().spawn(move || {
                s.fetch_add(1, Ordering::SeqCst);
                task();
                e.fetch_add(1, Ordering::SeqCst);
            })
        });
        assert!(matches!(result, Err(ParseError::Io(_))));
        assert_eq!(started.load(Ordering::SeqCst), 2);
        assert_eq!(exited.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn simultaneous_errors_deliver_earliest_even_when_later_finishes_first() {
        let barrier = Arc::new(Barrier::new(2));
        let b = barrier.clone();
        let mut pool = Pool::start_with(
            2,
            4,
            move |slot| {
                let id = u16::from_be_bytes([slot.input[5], slot.input[6]]);
                if id == 1 {
                    b.wait();
                    slot.decode(Validation::Compatible);
                } else {
                    slot.decode(Validation::Compatible);
                    b.wait();
                }
            },
            |f| thread::Builder::new().spawn(f),
        )
        .unwrap();

        let mut bad1 = event(1);
        bad1[13] = b'X';
        let mut bad2 = event(2);
        bad2[7..13].copy_from_slice(&86_400_000_000_000u64.to_be_bytes()[2..]);
        pool.enqueue(slot_for(bad1)).unwrap();
        pool.enqueue(slot_for(bad2)).unwrap();

        let first = pool.receive().unwrap();
        assert_eq!(
            first.batch.error,
            Some(StreamError {
                offset: 0,
                error: ParseError::InvalidField {
                    field: "event code",
                },
            })
        );
        let second = pool.receive().unwrap();
        assert_eq!(
            second.batch.error,
            Some(StreamError {
                offset: 0,
                error: ParseError::InvalidTimestamp {
                    value: 86_400_000_000_000,
                },
            })
        );
        pool.join().unwrap();
    }

    #[test]
    fn rejects_invalid_arguments_and_input_overflow() {
        assert!(matches!(
            Pool::new(0, 2, Validation::Compatible),
            Err(ParseError::InvalidArgument(_))
        ));
        assert!(matches!(
            Pool::new(MAX_WORKERS + 1, 2, Validation::Compatible),
            Err(ParseError::InvalidArgument(_))
        ));
        assert!(matches!(
            Pool::new(1, 0, Validation::Compatible),
            Err(ParseError::InvalidArgument(_))
        ));
        assert!(matches!(
            Pool::new(1, MAX_JOBS + 1, Validation::Compatible),
            Err(ParseError::InvalidArgument(_))
        ));
        let mut pool = Pool::new(1, 4, Validation::Compatible).unwrap();
        assert!(matches!(
            pool.enqueue(slot_for(vec![0; MAX_INPUT + 1])),
            Err(ParseError::StateError { .. })
        ));
        assert_eq!(pool.outstanding(), 0);
        pool.join().unwrap();
    }
}

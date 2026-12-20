//! Spreading one job over every core.
//!
//! The two things tiny does to a whole project at once (search it, and read
//! it for `goto function`) are a loop over files where no file needs
//! another's answer. Reading them one at a time leaves every core but one
//! idle while the user waits, so both hand the loop to [`par_map`] instead,
//! on as many threads as the machine has.
//!
//! Plain scoped threads rather than a thread-pool crate: the work arrives as
//! one batch, the threads live exactly as long as it, and nothing outlives the
//! call, which is all a pool would be for.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `work` over every item on every core, each answer kept at its item's index
/// so the result is the same as a plain loop would give.
///
/// Items are handed out one at a time from a shared counter rather than split
/// into fixed chunks up front, because what they cost is wildly uneven (one
/// generated parser is worth a thousand notes) and a fixed split leaves
/// cores idle behind whichever chunk drew the expensive ones.
pub fn par_map<T: Sync, R: Send>(items: &[T], work: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
    par_map_on(threads(), items, work)
}

/// [`par_map`] on no more than `most` threads.
///
/// For a job each of whose threads keeps memory of its own while the job's
/// results are in use: the allocator's pool for the thread, and whatever the
/// work builds for it, such as a grammar's patterns ready to run. Past a few
/// threads that grows with every core, while the answer comes no sooner.
pub fn par_map_on<T: Sync, R: Send>(
    most: usize,
    items: &[T],
    work: impl Fn(usize, &T) -> R + Sync,
) -> Vec<R> {
    let threads = most.max(1).min(items.len());
    let next = AtomicUsize::new(0);
    let mut out: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(i) else { break };
                        done.push((i, work(i, item)));
                    }
                    done
                })
            })
            .collect();
        for worker in workers {
            for (i, r) in worker.join().expect("a worker thread panicked") {
                out[i] = Some(r);
            }
        }
    });
    out.into_iter()
        .map(|r| r.expect("every item is taken by some worker"))
        .collect()
}

/// Hand what a big job freed back to the system, once it is over.
///
/// Memory let go of is kept by the allocator for the next time, and after a
/// job that built a lot on every core and let it all go, that is tens of
/// megabytes held for nothing until tiny quits. glibc's allocator gives it
/// back when asked; on macOS and Windows the allocator decides for itself, and
/// this does nothing.
pub fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: glibc's own function, which takes any size, only releases
        // memory nothing is using, and touches nothing of ours.
        unsafe {
            malloc_trim(0);
        }
    }
}

/// How many threads [`par_map`] will use, for callers that size their batches
/// by it. The system is asked once: some read a file or two to answer.
///
/// On Haiku it is one. Threads that ask for memory at the same time wait for
/// each other there, and a search took ten times as long on four.
pub fn threads() -> usize {
    static THREADS: OnceLock<usize> = OnceLock::new();
    *THREADS.get_or_init(|| {
        if cfg!(target_os = "haiku") {
            return 1;
        }
        std::thread::available_parallelism().map_or(1, |n| n.get())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_come_back_in_the_order_of_the_items() {
        let items: Vec<usize> = (0..1000).collect();
        let out = par_map(&items, |i, x| (i, x * 2));
        for (n, (i, doubled)) in out.into_iter().enumerate() {
            assert_eq!((i, doubled), (n, n * 2));
        }
    }

    #[test]
    fn nothing_to_do_is_nothing_done() {
        let out: Vec<u8> = par_map(&[] as &[u8], |_, x| *x);
        assert!(out.is_empty());
        let out: Vec<u8> = par_map_on(0, &[] as &[u8], |_, x| *x);
        assert!(out.is_empty());
    }

    #[test]
    fn no_more_threads_than_asked_for_and_never_none() {
        let items: Vec<usize> = (0..200).collect();
        for most in [0, 1, 3] {
            let ids = std::sync::Mutex::new(std::collections::HashSet::new());
            let out = par_map_on(most, &items, |_, x| {
                ids.lock().unwrap().insert(std::thread::current().id());
                x + 1
            });
            assert_eq!(out, (1..=200).collect::<Vec<_>>(), "all of it, in order");
            let used = ids.lock().unwrap().len();
            assert!((1..=most.max(1)).contains(&used), "{most}: {used} threads");
        }
    }
}

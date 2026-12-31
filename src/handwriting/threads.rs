//! Work in other threads, or in this one where the computer can start no more:
//! none of it may be lost for that, or end the program.

use std::sync::mpsc::channel;
use std::thread::Builder;

/// Do `work` in a thread of its own, or here and now if none can be started.
pub fn in_background(work: impl FnOnce() + Send + 'static) {
    in_thread(work, Builder::new());
}

fn in_thread(work: impl FnOnce() + Send + 'static, builder: Builder) {
    // A thread that can't be started takes with it what it was given, so it
    // gets the work once it runs.
    let (tx, rx) = channel::<Box<dyn FnOnce() + Send>>();
    match builder.spawn(move || rx.recv().map(|work| work())) {
        Ok(_) => drop(tx.send(Box::new(work))),
        Err(_) => work(),
    }
}

/// What `work` makes of each of `items`, in their order, shared between the
/// processor's cores.
pub fn in_parallel<T: Sync, U: Send>(items: &[T], work: impl Fn(&T) -> U + Sync) -> Vec<U> {
    in_threads(items, work, Builder::new)
}

/// The same, with threads from `builder`.
fn in_threads<T: Sync, U: Send>(items: &[T], work: impl Fn(&T) -> U + Sync, builder: impl Fn() -> Builder) -> Vec<U> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(items.len());
    if threads < 2 {
        return items.iter().map(work).collect();
    }
    // In turns, as neighbours take about as long.
    let turn = |first: usize| items.iter().skip(first).step_by(threads).map(&work).collect::<Vec<U>>();
    let turn = &turn;
    let mut turns: Vec<_> = std::thread::scope(|scope| {
        let start = |first| builder().spawn_scoped(scope, move || turn(first));
        let others: Vec<_> = (1..threads).map(|first| (first, start(first))).collect();
        let done = others.into_iter().filter_map(|(first, other)| match other {
            Ok(other) => other.join().ok(),
            // No more threads can be had: this one does the work.
            Err(_) => Some(turn(first)),
        });
        std::iter::once(turn(0)).chain(done).map(Vec::into_iter).collect()
    });
    (0..items.len()).filter_map(|i| turns.get_mut(i % threads)?.next()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impossible() -> Builder {
        Builder::new().stack_size(1 << 60)
    }

    #[test]
    fn work_in_parallel_keeps_its_order() {
        let items: Vec<usize> = (0..100).collect();
        assert_eq!(in_parallel(&items, |i| i * 2), items.iter().map(|i| i * 2).collect::<Vec<_>>());
        assert!(in_parallel(&[] as &[usize], |i| *i).is_empty());
        // Nor is any lost if no thread can be started.
        assert!(impossible().spawn(|| ()).is_err());
        assert_eq!(in_threads(&items, |i| i * 2, impossible), in_parallel(&items, |i| i * 2));
    }

    #[test]
    fn work_in_the_background_is_always_done() {
        for builder in [Builder::new(), impossible()] {
            let (tx, rx) = channel();
            in_thread(move || tx.send(5).unwrap(), builder);
            assert_eq!(rx.recv(), Ok(5));
        }
    }
}

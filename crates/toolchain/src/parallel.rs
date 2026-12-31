//! Does the same with many things on all processors at once.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// The answers come in the order of the items.
pub fn map<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(items.len()));
    let threads = thread::available_parallelism()
        .map_or(2, usize::from)
        .min(items.len());
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        return;
                    };
                    let result = work(item);
                    results
                        .lock()
                        .expect("no thread fails")
                        .push((index, result));
                }
            });
        }
    });
    let mut results = results.into_inner().expect("no thread fails");
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_the_order() {
        let numbers: Vec<u32> = (0..500).collect();
        let doubled: Vec<u32> = (0..500).map(|it| it * 2).collect();
        assert_eq!(super::map(&numbers, |it| it * 2), doubled);
        assert!(super::map(&[0; 0], |it| *it).is_empty());
    }
}

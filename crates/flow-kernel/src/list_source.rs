//! A random-access list a virtualized `<List>` or `<Each>` reads by
//! `count` and `get(index)`, instead of a materialized array.
//!
//! Notifications coalesce inside [`ReadonlyListSource::batch`]: a `reset`
//! replaces every edit still pending, splices at the same index merge, and
//! overlapping updates merge. One flush delivers the coalesced batch.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

use crate::prelude::*;

/// What a [`ReadonlyListSource`] tells its listeners, after coalescing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSourceChange {
    /// The whole list was replaced. Readers take `count` and `get` again.
    Reset,
    /// `removed` items at `at` were replaced by `added` items.
    Splice {
        /// The first changed index.
        at: u32,
        /// How many items were removed.
        removed: u32,
        /// How many items were inserted.
        added: u32,
    },
    /// `count` items at `at` changed in place.
    Update {
        /// The first changed index.
        at: u32,
        /// How many items changed.
        count: u32,
    },
}

/// Random access to items a list has not copied.
pub trait ListSource {
    /// The item `get` returns.
    type Item;

    /// How many items there are.
    fn count(&self) -> usize;

    /// The item at `index`, when it is in range.
    fn get(&self, index: usize) -> Option<Self::Item>;
}

struct Inner<T> {
    items: RefCell<Vec<T>>,
    /// Bumped when the list's shape changes, so a tracked count re-reads.
    /// Created on the first tracked read, under that computation's owner.
    /// A source built outside an owner still coalesces; it just cannot
    /// notify a view.
    tick: RefCell<Option<Signal<u32>>>,
    depth: Cell<u32>,
    pending: RefCell<Vec<ListSourceChange>>,
    last: RefCell<Vec<ListSourceChange>>,
    gets: RefCell<Vec<usize>>,
    counts: Cell<u32>,
    reads: AtomicUsize,
    max_read: AtomicUsize,
}

/// A list read by index. `T` is cloned into the row that asks for it.
///
/// [`Self::batch`] coalesces the `reset`, `splice` and `update`
/// notifications made inside it into one flush.
#[derive(Clone)]
pub struct ReadonlyListSource<T> {
    inner: Rc<Inner<T>>,
}

impl<T> ReadonlyListSource<T> {
    /// A source over `items`.
    pub fn from_vec(items: Vec<T>) -> Self {
        Self {
            inner: Rc::new(Inner {
                items: RefCell::new(items),
                tick: RefCell::new(None),
                depth: Cell::new(0),
                pending: RefCell::new(Vec::new()),
                last: RefCell::new(Vec::new()),
                gets: RefCell::new(Vec::new()),
                counts: Cell::new(0),
                reads: AtomicUsize::new(0),
                max_read: AtomicUsize::new(0),
            }),
        }
    }

    /// How many times [`ListSource::count`] ran.
    pub fn count_calls(&self) -> u32 {
        self.inner.counts.get()
    }

    /// The indexes [`ListSource::get`] was asked for, in order.
    pub fn gets(&self) -> Vec<usize> {
        self.inner.gets.borrow().clone()
    }

    /// How many `get` calls ran (safe to read off the engine thread).
    pub fn read_count(&self) -> usize {
        self.inner.reads.load(Ordering::Relaxed)
    }

    /// The greatest index `get` was asked for, or 0 when none was.
    pub fn max_read_index(&self) -> usize {
        self.inner.max_read.load(Ordering::Relaxed)
    }

    /// The notifications the last flush delivered.
    pub fn last_flush(&self) -> Vec<ListSourceChange> {
        self.inner.last.borrow().clone()
    }

    /// A count a virtualized list can track: it re-reads after `reset` and
    /// `splice`.
    pub fn tracked_count(&self) -> impl Fn() -> usize + 'static
    where
        T: 'static,
    {
        let inner = Rc::clone(&self.inner);
        move || {
            let tick = {
                let mut slot = inner.tick.borrow_mut();
                if slot.is_none() {
                    *slot = Some(signal(0));
                }
                slot.expect("just stored")
            };
            tick.get();
            inner.items.borrow().len()
        }
    }

    /// Runs `body`, then delivers one coalesced notification batch.
    pub fn batch(&self, body: impl FnOnce()) {
        self.inner.depth.set(self.inner.depth.get() + 1);
        body();
        let depth = self.inner.depth.get() - 1;
        self.inner.depth.set(depth);
        if depth == 0 {
            self.flush();
        }
    }

    /// Replaces every item. A pending batch keeps only this `reset`.
    pub fn reset(&self, items: Vec<T>) {
        *self.inner.items.borrow_mut() = items;
        self.inner.pending.borrow_mut().clear();
        self.queue(ListSourceChange::Reset);
    }

    /// Removes `removed` items at `at` and inserts `added` there.
    pub fn splice(&self, at: u32, removed: u32, added: Vec<T>)
    where
        T: 'static,
    {
        let added_len = added.len() as u32;
        {
            let mut items = self.inner.items.borrow_mut();
            let at = (at as usize).min(items.len());
            let removed = removed.min((items.len() - at) as u32) as usize;
            items.splice(at..at + removed, added);
        }
        self.queue(ListSourceChange::Splice {
            at,
            removed,
            added: added_len,
        });
    }

    /// Writes `value` at `index` and notifies an update of that one item.
    pub fn set(&self, index: usize, value: T) {
        if let Some(slot) = self.inner.items.borrow_mut().get_mut(index) {
            *slot = value;
        }
        self.queue(ListSourceChange::Update {
            at: index as u32,
            count: 1,
        });
    }

    /// Notifies that `count` items at `at` changed in place.
    pub fn update(&self, at: u32, count: u32) {
        if count == 0 {
            return;
        }
        self.queue(ListSourceChange::Update { at, count });
    }

    fn queue(&self, change: ListSourceChange) {
        {
            let mut pending = self.inner.pending.borrow_mut();
            if pending.last() == Some(&ListSourceChange::Reset) {
                return;
            }
            coalesce(&mut pending, change);
        }
        if self.inner.depth.get() == 0 {
            self.flush();
        }
    }

    fn flush(&self) {
        let pending = std::mem::take(&mut *self.inner.pending.borrow_mut());
        if pending.is_empty() {
            return;
        }
        *self.inner.last.borrow_mut() = pending;
        let tick = self.inner.tick.borrow().as_ref().copied();
        if let Some(tick) = tick.filter(|tick| tick.is_live()) {
            tick.update(|n| *n = n.wrapping_add(1));
        }
    }
}

impl<T: Clone> ListSource for ReadonlyListSource<T> {
    type Item = T;

    fn count(&self) -> usize {
        self.inner.counts.set(self.inner.counts.get() + 1);
        self.inner.items.borrow().len()
    }

    fn get(&self, index: usize) -> Option<T> {
        self.inner.gets.borrow_mut().push(index);
        self.inner.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.max_read.fetch_max(index, Ordering::Relaxed);
        self.inner.items.borrow().get(index).cloned()
    }
}

fn coalesce(pending: &mut Vec<ListSourceChange>, change: ListSourceChange) {
    match change {
        ListSourceChange::Reset => {
            pending.clear();
            pending.push(ListSourceChange::Reset);
        }
        ListSourceChange::Splice { at, removed, added } => {
            if let Some(ListSourceChange::Splice {
                at: prev,
                removed: old_removed,
                added: old_added,
            }) = pending.last_mut()
                && *prev == at
            {
                *old_removed += removed;
                *old_added += added;
                return;
            }
            pending.push(change);
        }
        ListSourceChange::Update { at, count } => {
            if let Some(ListSourceChange::Update {
                at: prev,
                count: old,
            }) = pending.last_mut()
            {
                let end = *prev + *old;
                let next = at + count;
                if at <= end && *prev <= next {
                    let start = (*prev).min(at);
                    *old = end.max(next) - start;
                    *prev = start;
                    return;
                }
            }
            pending.push(change);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_reads_count_once_and_only_its_indexes() {
        let source = ReadonlyListSource::from_vec((0..10_000).collect::<Vec<_>>());
        assert_eq!(source.count(), 10_000);
        let window: Vec<_> = (40..60).filter_map(|i| source.get(i)).collect();
        assert_eq!(window, (40..60).collect::<Vec<_>>());
        assert_eq!(source.count_calls(), 1);
        assert_eq!(source.gets(), (40..60).collect::<Vec<_>>());
        assert!(source.max_read_index() < 60);
    }

    #[test]
    fn a_batch_coalesces_reset_splice_and_update() {
        let source = ReadonlyListSource::from_vec(vec!["a".to_owned(), "b".to_owned()]);
        source.batch(|| {
            source.splice(2, 0, vec!["c".into()]);
            source.splice(2, 0, vec!["d".into()]);
            source.update(0, 1);
            source.update(1, 1);
        });
        assert_eq!(
            source.last_flush(),
            vec![
                ListSourceChange::Splice {
                    at: 2,
                    removed: 0,
                    added: 2,
                },
                ListSourceChange::Update { at: 0, count: 2 },
            ]
        );
        assert_eq!(source.count(), 4);

        source.batch(|| {
            source.reset(vec!["z".into()]);
            source.splice(1, 0, vec!["y".into()]);
            source.update(0, 1);
        });
        assert_eq!(source.last_flush(), vec![ListSourceChange::Reset]);
        assert_eq!(source.get(0).as_deref(), Some("z"));
    }
}

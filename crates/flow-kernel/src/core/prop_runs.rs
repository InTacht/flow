//! Batching consecutive Rust-component prop updates emitted by a single JS
//! element update run.

use super::*;

/// Where in an op queue each run of one component's props begins and ends:
/// the ops one element update wrote together, as only the writer knows
/// ([`Core::apply_run`] applies a run in one batch). A host records them as
/// it queues ops: `begin` when an update starts, `end` when it ends, and
/// hands them over with the ops (`take`).
#[doc(hidden)]
#[derive(Default)]
pub struct PropRuns {
    /// The runs that ended, sorted, never overlapping, two ops or more.
    runs: Vec<std::ops::Range<usize>>,
    /// Where the runs that have not ended began; the innermost is last.
    open: Vec<usize>,
}

/// What a host hands over when its queue is drained: the ops, and where in
/// `ops` each run of one component's props begins and ends (what one element
/// update wrote).
#[derive(Default)]
pub struct TakenOps {
    /// The ops, in the order they were queued.
    pub ops: Vec<Op>,
    /// Ranges of `ops`, sorted and never overlapping, two ops or more each.
    pub runs: Vec<std::ops::Range<usize>>,
}

impl PropRuns {
    /// An update starts with `queued` ops in the queue.
    pub fn begin(&mut self, queued: usize) {
        self.open.push(queued);
    }

    /// The innermost update ends with `queued` ops in the queue: the ops
    /// since its start are a run. A run inside it (a getter that updated a
    /// component) is part of it.
    pub fn end(&mut self, queued: usize) {
        let Some(start) = self.open.pop() else {
            return;
        };
        if queued < start + 2 {
            return;
        }
        while self.runs.last().is_some_and(|last| last.start >= start) {
            self.runs.pop();
        }
        self.runs.push(start..queued);
    }

    /// The queue was emptied into a vector that held `base` ops: appends the
    /// ended runs to `out`, moved to that vector's positions. An update
    /// still open goes on from the start of the new queue, as its ops before
    /// the take are no longer here.
    pub fn take(&mut self, base: usize, out: &mut Vec<std::ops::Range<usize>>) {
        out.extend(self.runs.drain(..).map(|r| base + r.start..base + r.end));
        self.open.fill(0);
    }

    /// The queue was emptied and the runs are not wanted.
    pub fn forget(&mut self) {
        self.runs.clear();
        self.open.fill(0);
    }
}

impl<M: TextEngine> Core<M> {
    /// Applies `op` and up to `run` following ops of the same Rust-prop node
    /// in one reactive batch.
    #[doc(hidden)]
    pub fn apply_run<I: Iterator<Item = Op>>(
        &mut self,
        op: Op,
        ops: &mut std::iter::Peekable<I>,
        run: usize,
    ) -> Result<(), ApplyError> {
        let Some(id) = rust_prop_node(&op) else {
            return self.apply(op);
        };
        let joins = |next: &Op| rust_prop_node(next) == Some(id);
        if run == 0 || !ops.peek().is_some_and(joins) {
            return self.apply(op);
        }
        let _entered = self.components.runtime.enter();
        crate::element::batch(|| {
            self.apply(op)?;
            for _ in 0..run {
                let Some(next) = ops.next_if(joins) else {
                    break;
                };
                self.apply(next)?;
            }
            Ok(())
        })
    }
}

/// The node whose Rust prop `op` sets.
fn rust_prop_node(op: &Op) -> Option<NodeId> {
    match op {
        Op::SetProp {
            id,
            prop: Prop::RustProp(..),
        } => Some(*id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::PropRuns;

    fn taken(runs: &mut PropRuns, base: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        runs.take(base, &mut out);
        out.into_iter().map(|r| (r.start, r.end)).collect()
    }

    #[test]
    fn an_update_of_two_ops_or_more_is_a_run_and_one_op_is_not() {
        let mut runs = PropRuns::default();
        runs.begin(0);
        runs.end(1);
        runs.begin(1);
        runs.end(4);
        assert_eq!(taken(&mut runs, 10), [(11, 14)]);
    }

    #[test]
    fn an_update_inside_an_update_is_part_of_it() {
        let mut runs = PropRuns::default();
        runs.begin(2);
        runs.begin(3);
        runs.end(6);
        runs.end(8);
        assert_eq!(taken(&mut runs, 0), [(2, 8)]);
    }

    #[test]
    fn a_take_in_an_open_update_moves_its_start_to_the_new_queue() {
        let mut runs = PropRuns::default();
        runs.begin(5);
        runs.begin(7);
        assert_eq!(taken(&mut runs, 0), []);
        runs.end(1);
        runs.end(3);
        assert_eq!(taken(&mut runs, 0), [(0, 3)]);
    }

    #[test]
    fn forget_drops_the_runs_and_moves_the_open_starts_too() {
        let mut runs = PropRuns::default();
        runs.begin(0);
        runs.begin(1);
        runs.end(3);
        runs.forget();
        runs.end(4);
        assert_eq!(taken(&mut runs, 0), [(0, 4)]);
    }
}

//! Derive necessary conditions from the same parsed tree used to emit the NFA.
//! No candidate decision parses the user's pattern a second time. Each AST
//! leaf contributes at most once, irrespective of the repetition count.

use super::{Node, NodeKind, Predicate, RegexError, reserve};

const MAX_PROBES: usize = 16;

#[derive(Debug)]
enum Op {
    Contains(usize, usize),
    Both(usize, usize),
    Either(usize, usize),
}

/// Bounded Boolean tree over ranges of a single string. A missing condition
/// means "unknown". It may be dropped from a conjunction, never a disjunction.
/// Postfix extraction is linked once, so evaluating a decisive branch skips
/// all unnecessary probes without allocating or traversing their subtrees.
#[derive(Debug)]
pub(in crate::regex) struct LiteralPlan {
    text: String,
    program: Vec<Op>,
    probes: usize,
}

impl LiteralPlan {
    pub(super) fn compile(nodes: &[Node], root: usize, bytes: usize) -> Result<Self, RegexError> {
        let mut plan = Self { text: String::new(), program: Vec::new(), probes: 0 };
        plan.text.try_reserve_exact(bytes).map_err(|_| RegexError::AllocationFailed)?;
        reserve(&mut plan.program, MAX_PROBES * 2 - 1)?;
        plan.expression(nodes, root);
        plan.link();
        Ok(plan)
    }

    pub(in crate::regex) fn count(&self) -> usize { self.probes }

    pub(in crate::regex) fn probes(&self) -> impl Iterator<Item = &str> + '_ {
        self.program.iter().filter_map(|op| match *op {
            Op::Contains(start, end) => Some(&self.text[start..end]),
            Op::Both(..) | Op::Either(..) => None,
        })
    }

    pub(in crate::regex) fn evaluate(&self, mut present: impl FnMut(&str) -> bool) -> Option<bool> {
        let root = self.program.len().checked_sub(1)?;
        Some(self.evaluate_at(root, &mut present))
    }

    fn evaluate_at(&self, root: usize, present: &mut impl FnMut(&str) -> bool) -> bool {
        // At most sixteen probes and fifteen binary nodes, all linked backward.
        match self.program[root] {
            Op::Contains(start, end) => present(&self.text[start..end]),
            Op::Both(left, right) => self.evaluate_at(left, present) && self.evaluate_at(right, present),
            Op::Either(left, right) => self.evaluate_at(left, present) || self.evaluate_at(right, present),
        }
    }

    fn link(&mut self) {
        let mut roots = [0; MAX_PROBES];
        let mut depth = 0;
        for (index, op) in self.program.iter_mut().enumerate() {
            match op {
                Op::Contains(..) => {
                    roots[depth] = index;
                    depth += 1;
                }
                Op::Both(left, right) | Op::Either(left, right) => {
                    debug_assert!(depth >= 2);
                    depth -= 1;
                    *left = roots[depth - 1];
                    *right = roots[depth];
                    roots[depth - 1] = index;
                }
            }
        }
        debug_assert_eq!(depth, usize::from(!self.program.is_empty()));
    }

    fn expression(&mut self, nodes: &[Node], root: usize) -> bool {
        if nodes[root].nullable || self.probes == MAX_PROBES { return false; }
        let mut run = self.text.len();
        let mut have_term = false;
        self.sequence(nodes, root, &mut run, &mut have_term);
        self.flush(run, &mut have_term);
        have_term
    }

    fn flush(&mut self, run: usize, have_term: &mut bool) {
        if self.text.len() - run < 3 || self.probes == MAX_PROBES { return; }
        self.program.push(Op::Contains(run, self.text.len()));
        self.probes += 1;
        if *have_term { self.program.push(Op::Both(0, 0)); }
        *have_term = true;
    }

    fn sequence(&mut self, nodes: &[Node], id: usize, run: &mut usize, have_term: &mut bool) {
        if self.probes == MAX_PROBES { return; }
        match nodes[id].kind {
            NodeKind::Concat(left, right) => {
                self.sequence(nodes, left, run, have_term);
                self.sequence(nodes, right, run, have_term);
            }
            NodeKind::Atom(Predicate::Literal(ch)) => self.text.push(ch),
            // Assertions and erased repetitions consume no text, even if
            // they make a particular string impossible.
            NodeKind::Empty | NodeKind::Anchor(_) | NodeKind::Counted { maximum: Some(0), .. } => {}
            _ => {
                self.flush(*run, have_term);
                let emitted = match nodes[id].kind {
                    NodeKind::Alt(left, right) => {
                        let mark = (self.program.len(), self.probes);
                        if self.expression(nodes, left) && self.expression(nodes, right) {
                            self.program.push(Op::Either(0, 0));
                            true
                        } else {
                            // An unconstrained branch or exhausted probe cap
                            // invalidates this entire alternative.
                            self.program.truncate(mark.0);
                            self.probes = mark.1;
                            false
                        }
                    }
                    NodeKind::Repeat { child, kind: '+' }
                    | NodeKind::Counted { child, minimum: 1.., .. } => self.expression(nodes, child),
                    _ => false,
                };
                if emitted {
                    if *have_term { self.program.push(Op::Both(0, 0)); }
                    *have_term = true;
                }
                // Never join literals across an optional or variable-width
                // term. A required repetition needs only one witnessed copy.
                *run = self.text.len();
            }
        }
    }
}

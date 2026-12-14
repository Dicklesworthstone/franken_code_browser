//! Derive necessary conditions from the same parsed tree used to emit the NFA.
//! No candidate decision parses the user's pattern a second time. Each AST
//! leaf contributes at most once, irrespective of the repetition count.

use super::{Node, NodeKind, Predicate, RegexError, reserve};

const MAX_PROBES: usize = 16;

#[derive(Debug)]
enum Op {
    Contains(usize, usize),
    Both,
    Either,
}

/// Postfix program over ranges of a single string. A missing condition means
/// "unknown". It may be dropped from a conjunction, never from a disjunction.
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
        Ok(plan)
    }

    pub(in crate::regex) fn count(&self) -> usize { self.probes }

    pub(in crate::regex) fn evaluate(&self, mut present: impl FnMut(&str) -> bool) -> Option<bool> {
        if self.program.is_empty() { return None; }
        let mut stack = [false; MAX_PROBES];
        let mut depth = 0;
        for op in &self.program {
            match *op {
                Op::Contains(start, end) => {
                    stack[depth] = present(&self.text[start..end]);
                    depth += 1;
                }
                Op::Both | Op::Either => {
                    depth -= 1;
                    let right = stack[depth];
                    if matches!(op, Op::Both) { stack[depth - 1] &= right; }
                    else { stack[depth - 1] |= right; }
                }
            }
        }
        debug_assert_eq!(depth, 1);
        Some(stack[0])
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
        if *have_term { self.program.push(Op::Both); }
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
                            self.program.push(Op::Either);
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
                    if *have_term { self.program.push(Op::Both); }
                    *have_term = true;
                }
                // Never join literals across an optional or variable-width
                // term. A required repetition needs only one witnessed copy.
                *run = self.text.len();
            }
        }
    }
}

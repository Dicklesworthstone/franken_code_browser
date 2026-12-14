use super::*;
use std::{iter::Peekable, str::Chars};

mod literals;
pub(super) use literals::LiteralPlan;

const MAX_NESTING: usize = 32;

enum NodeKind {
    Empty, Atom(Predicate), Anchor(Anchor), Concat(usize, usize), Alt(usize, usize),
    Repeat { child: usize, kind: char },
    Counted { child: usize, minimum: usize, maximum: Option<usize> },
}
struct Node { kind: NodeKind, nullable: bool }
struct Parser<'a> {
    chars: Peekable<Chars<'a>>, nodes: Vec<Node>, depth: usize,
    multiline: bool, dot_all: bool,
}

pub(super) fn compile(pattern: &str) -> Result<RegexPattern, RegexError> {
    if pattern.is_empty() { return Err(RegexError::EmptyPattern); }
    if pattern.len() > MAX_REGEX_PATTERN_BYTES { return Err(RegexError::PatternTooLong); }
    let mut parser = Parser { chars: pattern.chars().peekable(), nodes: Vec::new(), depth: 0,
        multiline: false, dot_all: false };
    reserve(&mut parser.nodes, MAX_REGEX_STATES)?;
    parser.leading_flags()?;
    let root = parser.alternative()?;
    if parser.chars.next().is_some() { return Err(RegexError::Syntax); }
    if parser.nodes[root].nullable { return Err(RegexError::NullablePattern); }
    // Admit the complete expanded program before emitting instructions or
    // copying class predicates. Nested counts share the fixed NFA budget.
    state_cost(&parser.nodes, root)?;
    let mut instructions = Vec::new();
    reserve(&mut instructions, MAX_REGEX_STATES)?;
    instructions.push(Instruction::Accept);
    let start = emit(&parser.nodes, root, 0, &mut instructions)?;
    let mut order = Vec::new();
    reserve(&mut order, instructions.len())?;
    let mut visited = vec![0u8; instructions.len()];
    for state in 0..instructions.len() {
        ordered(state, &instructions, &mut visited, &mut order)?;
    }
    let max_match_scalars = maximum_width(&parser.nodes, root);
    let literals = LiteralPlan::compile(&parser.nodes, root, pattern.len())?;
    let mut syntax = String::new();
    syntax.try_reserve_exact(pattern.len()).map_err(|_| RegexError::AllocationFailed)?;
    syntax.push_str(pattern);
    Ok(RegexPattern { program: Arc::new(RegexProgram {
        syntax, instructions, start, order, max_match_scalars, literals,
    }) })
}

fn maximum_width(nodes: &[Node], node: usize) -> Option<usize> {
    match &nodes[node].kind {
        NodeKind::Empty | NodeKind::Anchor(_) => Some(0),
        NodeKind::Atom(_) => Some(1),
        NodeKind::Concat(left, right) =>
            maximum_width(nodes, *left)?.checked_add(maximum_width(nodes, *right)?),
        NodeKind::Alt(left, right) => Some(maximum_width(nodes, *left)?.max(maximum_width(nodes, *right)?)),
        NodeKind::Repeat { child, kind: '?' } => maximum_width(nodes, *child),
        NodeKind::Repeat { .. } | NodeKind::Counted { maximum: None, .. } => None,
        NodeKind::Counted { maximum: Some(0), .. } => Some(0),
        NodeKind::Counted { child, maximum: Some(maximum), .. } =>
            maximum_width(nodes, *child)?.checked_mul(*maximum),
    }
}

impl Parser<'_> {
    /// Preserve the existing zero-AST-cost admission for leading flag groups.
    /// A scoped group belongs to the ordinary parser and restores its parent.
    fn leading_flags(&mut self) -> Result<(), RegexError> {
        loop {
            let mut look = self.chars.clone();
            if look.next() != Some('(') || look.next() != Some('?') {
                return Ok(());
            }
            while look.peek().is_some_and(|ch| matches!(ch, 'm' | 's' | '-')) { look.next(); }
            if look.next() != Some(')') { return Ok(()); }
            self.chars.next(); self.chars.next();
            self.flag_group()?;
        }
    }
    fn node(&mut self, kind: NodeKind, nullable: bool) -> Result<usize, RegexError> {
        if self.nodes.len() == MAX_REGEX_STATES { return Err(RegexError::StateLimit); }
        let id = self.nodes.len(); self.nodes.push(Node { kind, nullable }); Ok(id)
    }
    fn alternative(&mut self) -> Result<usize, RegexError> {
        let mut node = self.sequence()?;
        while self.chars.peek() == Some(&'|') {
            self.chars.next();
            let right = self.sequence()?;
            let nullable = self.nodes[node].nullable || self.nodes[right].nullable;
            node = self.node(NodeKind::Alt(node, right), nullable)?;
        }
        Ok(node)
    }
    fn sequence(&mut self) -> Result<usize, RegexError> {
        let mut sequence: Option<usize> = None;
        while self.chars.peek().is_some_and(|&ch| ch != ')' && ch != '|') {
            let atom = self.atom()?;
            let node = if self.chars.peek().is_some_and(|ch| matches!(ch, '*' | '+' | '?' | '{')) {
                if self.nodes[atom].nullable { return Err(RegexError::NullableRepetition); }
                let kind = self.chars.next().ok_or(RegexError::Syntax)?;
                let node = if kind == '{' {
                    let (minimum, maximum) = self.counts()?;
                    self.node(NodeKind::Counted { child: atom, minimum, maximum }, minimum == 0)?
                } else {
                    self.node(NodeKind::Repeat { child: atom, kind }, kind != '+')?
                };
                if self.chars.peek().is_some_and(|ch| matches!(ch, '*' | '+' | '?' | '{')) {
                    return Err(RegexError::UnsupportedSyntax);
                }
                node
            } else { atom };
            sequence = Some(if let Some(left) = sequence {
                let nullable = self.nodes[left].nullable && self.nodes[node].nullable;
                self.node(NodeKind::Concat(left, node), nullable)?
            } else { node });
        }
        match sequence { Some(node) => Ok(node), None => self.node(NodeKind::Empty, true) }
    }
    /// Count limits apply while parsing, before cloning any child instructions.
    /// Since repeated operands must consume a scalar, a count above the state
    /// ceiling cannot fit an admitted program, even with an open upper bound.
    fn count(&mut self) -> Result<usize, RegexError> {
        let mut count = 0usize;
        let mut digits = 0;
        while let Some(&ch @ '0'..='9') = self.chars.peek() {
            self.chars.next();
            count = count.checked_mul(10).and_then(|n| n.checked_add((ch as u8 - b'0') as usize))
                .filter(|&n| n <= MAX_REGEX_STATES).ok_or(RegexError::StateLimit)?;
            digits += 1;
        }
        if digits == 0 { return Err(RegexError::Syntax); }
        Ok(count)
    }
    /// The opening brace has already been consumed. Whitespace, omitted lower
    /// bounds and signed counts have no alternate interpretation.
    fn counts(&mut self) -> Result<(usize, Option<usize>), RegexError> {
        let minimum = self.count()?;
        match self.chars.next() {
            Some('}') => Ok((minimum, Some(minimum))),
            Some(',') if self.chars.peek() == Some(&'}') => {
                self.chars.next();
                Ok((minimum, None))
            }
            Some(',') => {
                let maximum = self.count()?;
                if self.chars.next() != Some('}') || maximum < minimum { return Err(RegexError::Syntax); }
                Ok((minimum, Some(maximum)))
            }
            _ => Err(RegexError::Syntax),
        }
    }
    fn atom(&mut self) -> Result<usize, RegexError> {
        let kind = match self.chars.next().ok_or(RegexError::Syntax)? {
            '(' => {
                if self.depth == MAX_NESTING { return Err(RegexError::NestingLimit); }
                let enclosing_flags = (self.multiline, self.dot_all);
                if self.chars.peek() == Some(&'?') {
                    self.chars.next();
                    if self.chars.peek() == Some(&':') {
                        self.chars.next();
                    } else if !self.flag_group()? {
                        // A flag-only group affects later syntax in this scope,
                        // including later alternatives, without an instruction.
                        return self.node(NodeKind::Empty, true);
                    }
                }
                self.depth += 1;
                let child = self.alternative()?;
                self.depth -= 1;
                if self.chars.next() != Some(')') { return Err(RegexError::Syntax); }
                self.multiline = enclosing_flags.0;
                self.dot_all = enclosing_flags.1;
                return Ok(child);
            }
            '[' => NodeKind::Atom(self.class()?),
            '.' => NodeKind::Atom(Predicate::Dot(self.dot_all)),
            '^' => NodeKind::Anchor(if self.multiline { Anchor::LineStart } else { Anchor::Start }),
            '$' => NodeKind::Anchor(if self.multiline { Anchor::LineEnd } else { Anchor::End }),
            '\\' => match self.escape(false)? {
                Escape::Literal(ch) => NodeKind::Atom(Predicate::Literal(ch)),
                Escape::Class(item) => NodeKind::Atom(single_class(item)?),
                Escape::Anchor(anchor) => NodeKind::Anchor(anchor),
            },
            '{' | '}' => return Err(RegexError::UnsupportedSyntax),
            '*' | '+' | '?' | ')' | ']' => return Err(RegexError::Syntax),
            ch => NodeKind::Atom(Predicate::Literal(ch)),
        };
        let nullable = matches!(kind, NodeKind::Anchor(_));
        self.node(kind, nullable)
    }
    /// Consume the selector after `(?`; true denotes a scoped `:` body.
    fn flag_group(&mut self) -> Result<bool, RegexError> {
        let (mut multiline, mut dot_all) = (self.multiline, self.dot_all);
        let mut enabled = 0u8;
        let mut disabled = 0u8;
        let mut disabling = false;
        loop {
            match self.chars.next().ok_or(RegexError::Syntax)? {
                '-' => {
                    if disabling { return Err(RegexError::Syntax); }
                    disabling = true;
                }
                flag @ ('m' | 's') => {
                    let bit = if flag == 'm' { 1 } else { 2 };
                    if disabling {
                        if enabled & bit != 0 { return Err(RegexError::Syntax); }
                        disabled |= bit;
                    } else { enabled |= bit; }
                    if flag == 'm' { multiline = !disabling; }
                    else { dot_all = !disabling; }
                }
                end @ (':' | ')') => {
                    if enabled | disabled == 0 { return Err(RegexError::UnsupportedSyntax); }
                    if disabling && disabled == 0 { return Err(RegexError::Syntax); }
                    self.multiline = multiline;
                    self.dot_all = dot_all;
                    return Ok(end == ':');
                }
                _ => return Err(RegexError::UnsupportedSyntax),
            }
        }
    }
    fn escape(&mut self, in_class: bool) -> Result<Escape, RegexError> {
        let ch = self.chars.next().ok_or(RegexError::Syntax)?;
        Ok(match ch {
            'n' => Escape::Literal('\n'), 'r' => Escape::Literal('\r'),
            't' => Escape::Literal('\t'), 'f' => Escape::Literal('\x0c'),
            'v' => Escape::Literal('\x0b'), '0' => Escape::Literal('\0'),
            'd' | 'D' => Escape::Class(ClassItem::Digit(ch == 'D')),
            'w' | 'W' => Escape::Class(ClassItem::Word(ch == 'W')),
            's' | 'S' => Escape::Class(ClassItem::Space(ch == 'S')),
            'A' if !in_class => Escape::Anchor(Anchor::Start),
            'z' if !in_class => Escape::Anchor(Anchor::End),
            'b' | 'B' if !in_class => Escape::Anchor(Anchor::WordBoundary(ch == 'B')),
            ch if ch.is_ascii_punctuation() || ch == ' ' => Escape::Literal(ch),
            _ => return Err(RegexError::UnsupportedSyntax),
        })
    }
    fn class_atom(&mut self) -> Result<ClassItem, RegexError> {
        match self.chars.next().ok_or(RegexError::Syntax)? {
            '\\' => match self.escape(true)? {
                Escape::Literal(ch) => Ok(ClassItem::Range(ch, ch)),
                Escape::Class(item) => Ok(item),
                Escape::Anchor(_) => Err(RegexError::UnsupportedSyntax),
            },
            ']' => Err(RegexError::Syntax),
            ch => Ok(ClassItem::Range(ch, ch)),
        }
    }
    fn class(&mut self) -> Result<Predicate, RegexError> {
        let negated = self.chars.peek() == Some(&'^');
        if negated { self.chars.next(); }
        let mut items = Vec::new();
        while self.chars.peek().is_some_and(|&ch| ch != ']') {
            if items.len() == MAX_REGEX_STATES { return Err(RegexError::StateLimit); }
            // Reserve set-operation spellings for a separately qualified
            // grammar rather than silently treating them as literal unions.
            let mut look = self.chars.clone();
            if matches!((look.next(), look.next()),
                (Some('&'), Some('&')) | (Some('~'), Some('~'))
                | (Some('|'), Some('|')) | (Some('-'), Some('-'))) {
                return Err(RegexError::UnsupportedSyntax);
            }
            let first = self.class_atom()?;
            let item = if self.chars.peek() == Some(&'-') {
                self.chars.next();
                if self.chars.peek() == Some(&'-') { return Err(RegexError::UnsupportedSyntax); }
                if self.chars.peek() == Some(&']') {
                    reserve(&mut items, 2)?; items.push(first); items.push(ClassItem::Range('-', '-'));
                    continue;
                }
                let last = self.class_atom()?;
                match (first, last) {
                    (ClassItem::Range(a, b), ClassItem::Range(c, d)) if a == b && c == d && a <= c =>
                        ClassItem::Range(a, c),
                    _ => return Err(RegexError::Syntax),
                }
            } else { first };
            reserve(&mut items, 1)?; items.push(item);
        }
        if self.chars.next() != Some(']') || items.is_empty() { return Err(RegexError::Syntax); }
        Ok(Predicate::Class { negated, items })
    }
}

enum Escape { Literal(char), Class(ClassItem), Anchor(Anchor) }
fn single_class(item: ClassItem) -> Result<Predicate, RegexError> {
    let mut items = Vec::new(); reserve(&mut items, 1)?; items.push(item);
    Ok(Predicate::Class { negated: false, items })
}
fn append(instructions: &mut Vec<Instruction>, instruction: Instruction) -> Result<usize, RegexError> {
    if instructions.len() == MAX_REGEX_STATES { return Err(RegexError::StateLimit); }
    let id = instructions.len(); instructions.push(instruction); Ok(id)
}
fn copy_predicate(predicate: &Predicate) -> Result<Predicate, RegexError> {
    Ok(match predicate {
        Predicate::Literal(ch) => Predicate::Literal(*ch),
        Predicate::Dot(dot_all) => Predicate::Dot(*dot_all),
        Predicate::Class { negated, items } => {
            let mut copy = Vec::new(); reserve(&mut copy, items.len())?; copy.extend_from_slice(items);
            Predicate::Class { negated: *negated, items: copy }
        }
    })
}
fn state_cost(nodes: &[Node], node: usize) -> Result<usize, RegexError> {
    let cost = match &nodes[node].kind {
        NodeKind::Empty => Some(0),
        NodeKind::Atom(_) | NodeKind::Anchor(_) => Some(1),
        NodeKind::Concat(left, right) => state_cost(nodes, *left)?.checked_add(state_cost(nodes, *right)?),
        NodeKind::Alt(left, right) => state_cost(nodes, *left)?.checked_add(state_cost(nodes, *right)?)
            .and_then(|cost| cost.checked_add(1)),
        NodeKind::Repeat { child, .. } => state_cost(nodes, *child)?.checked_add(1),
        // A zero upper bound emits no child instructions, even when that
        // erased subtree would exceed the budget if it were expanded.
        NodeKind::Counted { maximum: Some(0), .. } => Some(0),
        NodeKind::Counted { child, minimum, maximum: Some(maximum) } =>
            state_cost(nodes, *child)?.checked_mul(*maximum)
                .and_then(|cost| cost.checked_add(*maximum - *minimum)),
        NodeKind::Counted { child, minimum, maximum: None } =>
            state_cost(nodes, *child)?.checked_mul((*minimum).max(1))
                .and_then(|cost| cost.checked_add(1)),
    };
    // Reserve one instruction for Accept; an exact 255-copy literal still fits.
    cost.filter(|&cost| cost < MAX_REGEX_STATES).ok_or(RegexError::StateLimit)
}
fn emit(nodes: &[Node], node: usize, next: usize, code: &mut Vec<Instruction>) -> Result<usize, RegexError> {
    match &nodes[node].kind {
        NodeKind::Empty => Ok(next),
        NodeKind::Atom(predicate) => append(code, Instruction::Consume(copy_predicate(predicate)?, next)),
        NodeKind::Anchor(anchor) => append(code, Instruction::Assert(*anchor, next)),
        NodeKind::Concat(left, right) => {
            let right = emit(nodes, *right, next, code)?;
            emit(nodes, *left, right, code)
        }
        NodeKind::Alt(left, right) => {
            let left = emit(nodes, *left, next, code)?;
            let right = emit(nodes, *right, next, code)?;
            append(code, Instruction::Split(left, right))
        }
        NodeKind::Repeat { child, kind: '?' } => {
            let child = emit(nodes, *child, next, code)?;
            append(code, Instruction::Split(child, next))
        }
        NodeKind::Repeat { child, kind } => {
            let repeat = append(code, Instruction::Split(next, next))?;
            let child = emit(nodes, *child, repeat, code)?;
            code[repeat] = Instruction::Split(child, next);
            Ok(if *kind == '+' { child } else { repeat })
        }
        NodeKind::Counted { child, minimum, maximum: Some(maximum) } => {
            // Emit from the suffix toward the start: each optional copy can
            // either consume its child or continue at the same input position.
            // append refuses before the instruction vector can exceed its
            // reserved capacity, including nested repetition expansion.
            let mut start = next;
            for _ in *minimum..*maximum {
                let copied = emit(nodes, *child, start, code)?;
                start = append(code, Instruction::Split(copied, start))?;
            }
            for _ in 0..*minimum { start = emit(nodes, *child, start, code)?; }
            Ok(start)
        }
        NodeKind::Counted { child, minimum, maximum: None } => {
            let repeat = append(code, Instruction::Split(next, next))?;
            let copied = emit(nodes, *child, repeat, code)?;
            code[repeat] = Instruction::Split(copied, next);
            let mut start = if *minimum == 0 { repeat } else { copied };
            // The loop's child already supplies the last mandatory copy.
            for _ in 1..*minimum { start = emit(nodes, *child, start, code)?; }
            Ok(start)
        }
    }
}
fn ordered(state: usize, code: &[Instruction], visited: &mut [u8], order: &mut Vec<usize>)
    -> Result<(), RegexError> {
    match visited[state] { 2 => return Ok(()), 1 => return Err(RegexError::NullableRepetition), _ => {} }
    visited[state] = 1;
    match code[state] {
        Instruction::Split(left, right) => {
            ordered(left, code, visited, order)?; ordered(right, code, visited, order)?;
        }
        Instruction::Assert(_, next) => ordered(next, code, visited, order)?,
        Instruction::Accept | Instruction::Consume(_, _) => {},
    }
    visited[state] = 2; order.push(state); Ok(())
}

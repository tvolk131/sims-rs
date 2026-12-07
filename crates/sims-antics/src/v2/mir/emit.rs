//! The emitter lowering writes one tree body through: a log of typed events (an instruction,
//! the header or closer of an `if` / `while` / labelled block, a raw region), plus marks for
//! trial lowering (rewind to a mark, split off or read what was written since one, take the log
//! out and put it back). [`assemble`] builds the MIR nodes of a finished log.

use std::borrow::Cow;

use super::*;

/// One thing lowering wrote: an instruction, a block's header or closer, or a raw region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// One simple instruction.
    Inst(Inst),
    /// `if COND {`: opens an `if` arm.
    If(Cond),
    /// `} else if COND {`: closes an arm and opens the next.
    ElseIf(Cond),
    /// `} else {`: closes the last arm and opens the `else` body.
    Else,
    /// `}`: closes the open block.
    End,
    /// `'label: while COND {` (no condition: `while true {`).
    While {
        label: Option<String>,
        cond: Option<Cond>,
    },
    /// `'label: {`.
    Block(String),
    /// A raw block's lines outside the modelled subset.
    Raw(RawRegion),
}

impl Event {
    /// The `.air` line the event prints as (a region's lines, joined by `\n`).
    pub(crate) fn line(&self) -> Cow<'_, str> {
        match self {
            Event::Inst(l) => Cow::Borrowed(l.text()),
            Event::If(c) => Cow::Owned(format!("if {c} {{")),
            Event::ElseIf(c) => Cow::Owned(format!("}} else if {c} {{")),
            Event::Else => Cow::Borrowed("} else {"),
            Event::End => Cow::Borrowed("}"),
            Event::While { label, cond } => {
                let label = label.as_ref().map_or(String::new(), |l| format!("'{l}: "));
                match cond {
                    Some(c) => Cow::Owned(format!("{label}while {c} {{")),
                    None => Cow::Owned(format!("{label}while true {{")),
                }
            }
            Event::Block(label) => Cow::Owned(format!("'{label}: {{")),
            Event::Raw(region) => Cow::Borrowed(region.text()),
        }
    }
}

/// A tree body under construction: the events written so far.
#[derive(Debug, Clone, Default)]
pub(crate) struct Emitter {
    events: Vec<Event>,
}

/// `.air`'s whitespace: what a line is trimmed of.
fn air_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n'])
}

impl Emitter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Writes one simple instruction (a blank one writes nothing; several lines write one
    /// instruction each).
    pub(crate) fn inst(&mut self, text: &str) {
        let text = air_trim(text);
        if text.contains('\n') {
            for line in text.lines() {
                self.inst(line);
            }
            return;
        }
        if text.is_empty() {
            return;
        }
        debug_assert!(
            !text.ends_with('{') && text != "}",
            "a block's header or closer written as an instruction: {text}"
        );
        self.events.push(Event::Inst(Inst::new(text)));
    }

    /// Opens `if COND {`.
    pub(crate) fn open_if(&mut self, cond: &str) {
        self.events.push(Event::If(Cond::new(air_trim(cond))));
    }

    /// Closes the open arm and opens `} else if COND {`.
    pub(crate) fn else_if(&mut self, cond: &str) {
        self.events.push(Event::ElseIf(Cond::new(air_trim(cond))));
    }

    /// Closes the open arm and opens `} else {`.
    pub(crate) fn open_else(&mut self) {
        self.events.push(Event::Else);
    }

    /// Closes the open block (`}`).
    pub(crate) fn close(&mut self) {
        self.events.push(Event::End);
    }

    /// Opens `'label: while COND {`; a condition that is `true` opens `while true {`, the
    /// condition-free loop.
    pub(crate) fn open_while(&mut self, label: Option<&str>, cond: &str) {
        let cond = air_trim(cond);
        self.events.push(Event::While {
            label: label.map(str::to_owned),
            cond: (cond != "true").then(|| Cond::new(cond)),
        });
    }

    /// Opens the labelled block `'label: {`.
    pub(crate) fn open_block(&mut self, label: &str) {
        self.events.push(Event::Block(label.to_owned()));
    }

    /// Writes a raw block's lines (trimmed, blank ones skipped): as MIR events when the block
    /// reads alone (`reads_alone`, [`tokens_read_alone`] of its tokens), each line is a MIR line
    /// and they balance alone ([`raw_events`]), and as one raw region otherwise.
    pub(crate) fn raw_lines<'a>(
        &mut self,
        lines: impl IntoIterator<Item = &'a str>,
        reads_alone: bool,
    ) {
        let lines: Vec<&str> = lines
            .into_iter()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            return;
        }
        match raw_events(&lines).filter(|_| reads_alone) {
            Some(events) => self.events.extend(events),
            None => self.events.push(Event::Raw(RawRegion::new(lines))),
        }
    }

    /// A position to come back to: everything written after it can be dropped or split off.
    pub(crate) fn mark(&self) -> usize {
        self.events.len()
    }

    /// Drops everything written after `mark`.
    pub(crate) fn truncate(&mut self, mark: usize) {
        self.events.truncate(mark);
    }

    /// Removes and returns everything written after `mark`.
    pub(crate) fn split_off(&mut self, mark: usize) -> Vec<Event> {
        self.events.split_off(mark)
    }

    /// Everything written after `mark`.
    pub(crate) fn since(&self, mark: usize) -> &[Event] {
        &self.events[mark..]
    }

    /// Everything written.
    pub(crate) fn events(&self) -> &[Event] {
        &self.events
    }

    /// Takes the events out, leaving the emitter empty.
    pub(crate) fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Replaces the events (after `take`).
    pub(crate) fn set(&mut self, events: Vec<Event>) {
        self.events = events;
    }

    /// Appends events written elsewhere.
    pub(crate) fn append(&mut self, events: impl IntoIterator<Item = Event>) {
        self.events.extend(events);
    }

    /// The events written.
    #[cfg(test)]
    pub(crate) fn into_events(self) -> Vec<Event> {
        self.events
    }
}

/// The `.air` lines `events` print as, unindented, joined by `\n`: for the text scans that look
/// across lines.
pub(crate) fn events_text(events: &[Event]) -> String {
    let mut text = String::new();
    for event in events {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&event.line());
    }
    text
}

/// The MIR nodes of `events`, a whole body: `None` when its headers and closers do not nest
/// (each block closed by the matching kind: `} else ..` only after an `if` arm, then `}`).
pub(crate) fn assemble(events: &[Event]) -> Option<Vec<Stmt>> {
    let mut pos = 0;
    let (nodes, end) = assemble_block(events, &mut pos)?;
    (end.is_none() && pos == events.len()).then_some(nodes)
}

/// How a nested block ended.
enum BlockEnd {
    Close,
    ElseIf(Cond),
    Else,
}

/// The nodes up to the event that closes the open block, and how it closes (`None` at the end).
fn assemble_block(events: &[Event], pos: &mut usize) -> Option<(Vec<Stmt>, Option<BlockEnd>)> {
    let mut nodes = Vec::new();
    while let Some(event) = events.get(*pos) {
        *pos += 1;
        match event {
            Event::Inst(l) => nodes.push(Stmt::Inst(l.clone())),
            Event::Raw(region) => nodes.push(Stmt::Raw(region.clone())),
            Event::End => return Some((nodes, Some(BlockEnd::Close))),
            Event::Else => return Some((nodes, Some(BlockEnd::Else))),
            Event::ElseIf(c) => return Some((nodes, Some(BlockEnd::ElseIf(c.clone())))),
            Event::If(cond) => {
                let mut arms = Vec::new();
                let mut else_body = None;
                let mut cond = cond.clone();
                loop {
                    let (body, end) = assemble_block(events, pos)?;
                    arms.push((cond, body));
                    match end? {
                        BlockEnd::Close => break,
                        BlockEnd::ElseIf(c) => cond = c,
                        BlockEnd::Else => {
                            let (body, end) = assemble_block(events, pos)?;
                            if !matches!(end?, BlockEnd::Close) {
                                return None;
                            }
                            else_body = Some(body);
                            break;
                        }
                    }
                }
                nodes.push(Stmt::If { arms, else_body });
            }
            Event::While { label, cond } => {
                let (body, end) = assemble_block(events, pos)?;
                if !matches!(end?, BlockEnd::Close) {
                    return None;
                }
                nodes.push(Stmt::While {
                    label: label.clone(),
                    cond: cond.clone(),
                    body,
                });
            }
            Event::Block(label) => {
                let (body, end) = assemble_block(events, pos)?;
                if !matches!(end?, BlockEnd::Close) {
                    return None;
                }
                nodes.push(Stmt::Block {
                    label: label.clone(),
                    body,
                });
            }
        }
    }
    Some((nodes, None))
}

/// The MIR events of a raw block's `lines` (trimmed, none blank): `None` unless each line is a
/// MIR line ([`raw_line_event`]) and they nest alone, as a block's lines do.
pub(crate) fn raw_events(lines: &[&str]) -> Option<Vec<Event>> {
    let events: Vec<Event> = lines
        .iter()
        .map(|l| raw_line_event(l))
        .collect::<Option<_>>()?;
    assemble(&events)?;
    Some(events)
}

/// The event a raw block's line (trimmed) is: an `if COND {` / `} else if COND {` / `} else {` /
/// `}` line, a `while COND {` or `'label: while COND {` header, a `'label: {` header (`COND`
/// holding no `;`, `{` or `}`, `label` an identifier), or one simple statement (exactly one
/// `;`, at the end, and no braces); `None` for any other line, and for one holding whitespace
/// `.air` refuses ([`air_whitespace_only`]), which only `.air`'s own read of the line keeps,
/// and for one that does not lex alone (a block comment or a string that runs on to the next
/// line). Each check looks at the line with its string literals' contents removed.
pub(crate) fn raw_line_event(line: &str) -> Option<Event> {
    if !air_whitespace_only(line) {
        return None;
    }
    // Only a block comment or a string can run on past the line.
    if (line.contains("/*") || line.contains("*/") || line.contains('"'))
        && crate::lexer::tokenize(line).is_err()
    {
        return None;
    }
    let s = strip_strings(line);
    if s == "}" {
        return Some(Event::End);
    }
    if s == "} else {" {
        return Some(Event::Else);
    }
    if let Some(cond) = header(&s, line, "} else if ") {
        return Some(Event::ElseIf(cond));
    }
    if let Some(cond) = header(&s, line, "if ") {
        return Some(Event::If(cond));
    }
    let (label, s, line) = match labelled(&s, line) {
        Some((label, s_rest, line_rest)) => (Some(label), s_rest, line_rest),
        None => (None, s.as_str(), line),
    };
    if let Some(label) = &label
        && s == "{"
    {
        return Some(Event::Block(label.clone()));
    }
    if let Some(cond) = header(s, line, "while ") {
        // `while true` is `.air`'s condition-free loop.
        let cond = (cond != "true").then_some(cond);
        return Some(Event::While { label, cond });
    }
    if label.is_some() {
        return None;
    }
    if !s.ends_with(';') || s.matches(';').count() != 1 || s.contains('{') || s.contains('}') {
        return None;
    }
    Some(Event::Inst(Inst::new(line)))
}

/// The Sim-tree entry save's local: the object the tree was entered with.
pub(crate) const SELF_OBJ: &str = "__self_obj";
/// An object tree's saved entry `stack_obj` (written first when a foreign access moves it).
pub(crate) const SAVED_STACK_OBJ: &str = "__saved_stack_obj";

/// A typed operation on the frame's stack object (`stack_obj`, the cursor most primitives
/// address through `stack.*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StackObjOp<'a> {
    /// `let NAME = stack_obj;`: keeps the cursor in a local (the entry save, a save before a
    /// temporary move, or a binding of the object the cursor holds).
    Save(&'a str),
    /// `stack_obj := VALUE;`: moves the cursor, or restores a saved one.
    Set(&'a str),
}

impl StackObjOp<'_> {
    /// The `.air` statement.
    pub(crate) fn text(&self) -> String {
        match self {
            StackObjOp::Save(name) => format!("let {name} = stack_obj;"),
            StackObjOp::Set(value) => format!("stack_obj := {value};"),
        }
    }
}

use std::mem::size_of;

use fcb_core::{ArenaOwnerId, ByteLength, ResourceAllocationId, ResourceBudget};
use fcb_document::source_highlight::{
    SourceHighlight, SourceHighlightError, SourceTokenRun, source_highlight,
    source_highlight_with_cancel,
};
use franken_markdown::highlight::{self, Span, Tok};

fn budget(capacity: u64) -> (ArenaOwnerId, ResourceBudget) {
    let owner = ArenaOwnerId::new(193).unwrap();
    (owner, ResourceBudget::new(owner, ByteLength::new(capacity)).unwrap())
}

fn allocation(value: u64) -> ResourceAllocationId {
    ResourceAllocationId::new(value).unwrap()
}

fn span_charge(text: &str) -> u64 {
    u64::try_from(size_of::<SourceHighlight>() + text.len().max(1) * size_of::<Span>()).unwrap()
}

fn retained_charge(result: &SourceHighlight) -> u64 {
    u64::try_from(size_of::<SourceHighlight>() + result.runs.capacity() * size_of::<SourceTokenRun>()).unwrap()
}

fn expected_role(kind: Tok) -> &'static str {
    match kind {
        Tok::Plain => "plain", Tok::Keyword => "keyword", Tok::Type => "type",
        Tok::Func => "function", Tok::Str => "string", Tok::Number => "number",
        Tok::Comment => "comment", Tok::Operator => "operator", Tok::Punct => "punctuation",
    }
}

#[test]
fn native_roles_match_whole_source_classification_in_context_sensitive_languages() {
    // These include lookahead and line-start contexts that cannot be reproduced
    // by assuming an arbitrary source chunk is a fresh, complete document.
    let cases = [
        ("py", "call (\n    \"🦀\"\n)\nobj.method  (42)\n"),
        ("cpp", "x #define Y 1\n#define Z 2\nstd::vector<int> value;\n"),
        ("rs", "/* outer /* nested 🦀 */ comment */\nfn x() { \"e\u{301}\"; }"),
        ("js", "const match = /x+/gi; const s = `😀 ${run (1)}`;\n"),
        ("html", "<script>const n = 1;</script><div class=\"x\">😀</div>"),
        ("unknown", "plain 🦀 text\n"),
    ];
    for (language, text) in cases {
        let (owner, budget) = budget(16 * 1024 * 1024);
        let result = source_highlight(text, language, &budget, allocation(1), owner).unwrap();
        let mut expected = Vec::new();
        for span in highlight::highlight(result.language, text) {
            let length = text[span.start..span.end].encode_utf16().count();
            expected.extend(std::iter::repeat_n(expected_role(span.kind), length));
        }
        let mut actual = Vec::new();
        for run in &result.runs {
            assert_eq!(run.start, u64::try_from(actual.len()).unwrap(), "{language}");
            assert_ne!(run.length, 0, "{language}");
            actual.extend(std::iter::repeat_n(run.role, usize::try_from(run.length).unwrap()));
        }
        assert_eq!(actual, expected, "{language}");
        assert_eq!(actual.len(), text.encode_utf16().count(), "{language}");
        assert!(result.runs.windows(2).all(|pair| pair[0].role != pair[1].role), "{language}");
    }
}

#[test]
fn large_unfinished_token_admits_scratch_and_retains_only_its_real_output() {
    let text = format!("/* 🦀 {}\nfn still_comment() {{}}\n", "x".repeat(1024 * 1024));
    let capacity = 32 * 1024 * 1024;
    let (owner, budget) = budget(capacity);
    let scratch = span_charge(&text);
    let result = source_highlight(&text, "rs", &budget, allocation(1), owner).unwrap();
    assert_eq!(result.runs.len(), 1);
    assert_eq!(result.runs[0].role, "comment");
    assert_eq!(result.runs[0].start, 0);
    assert_eq!(result.runs[0].length, u64::try_from(text.encode_utf16().count()).unwrap());
    let retained = retained_charge(&result);
    assert_eq!(budget.accounting().reserved().get(), retained);
    assert_eq!(budget.accounting().peak_reserved().get(),
        scratch + retained - u64::try_from(size_of::<SourceHighlight>()).unwrap());
    let old_worst_case = scratch
        + u64::try_from(text.len().max(1) * size_of::<SourceTokenRun>()).unwrap();
    assert!(old_worst_case > capacity);

    // The released scratch is immediately available while the native color
    // runs remain live; it must not stay charged to this capture's lifetime.
    let reclaimed = budget.try_reserve_managed(owner, allocation(2),
        ByteLength::new(capacity - retained)).unwrap();
    assert_eq!(budget.accounting().reserved().get(), capacity);
    drop(reclaimed);
    drop(result);
    assert_eq!(budget.accounting().reserved().get(), 0);
}

#[test]
fn dense_token_output_is_admitted_while_span_scratch_is_still_live() {
    let text = "0+".repeat(16 * 1024);
    let scratch = span_charge(&text);
    let (owner, budget) = budget(scratch);
    let result = source_highlight(&text, "rust", &budget, allocation(1), owner);
    assert!(matches!(result, Err(SourceHighlightError::Admission)));
    assert_eq!(budget.accounting().peak_reserved().get(), scratch);
    assert_eq!(budget.accounting().reserved().get(), 0);

    // A failed output admission also releases the allocation identity.
    let retry = source_highlight("fn ready() {}", "rust", &budget, allocation(1), owner).unwrap();
    assert!(retry.syntax_supported);
    drop(retry);
    assert_eq!(budget.accounting().reserved().get(), 0);
}

#[test]
fn cancellation_before_admission_does_not_reserve_any_bytes() {
    let (owner, budget) = budget(1);
    let result = source_highlight_with_cancel("fn ready() {}", "rust", &budget,
        allocation(1), owner, || true);
    assert!(matches!(result, Err(SourceHighlightError::Canceled)));
    assert_eq!(budget.accounting().reserved().get(), 0);
    assert_eq!(budget.accounting().peak_reserved().get(), 0);
}

#[test]
fn cancellation_during_dense_span_validation_releases_scratch() {
    let text = "0+".repeat(16 * 1024);
    let scratch = span_charge(&text);
    let (owner, budget) = budget(16 * 1024 * 1024);
    let mut scratch_checkpoints = 0;
    let result = source_highlight_with_cancel(&text, "rust", &budget, allocation(1), owner, || {
        if budget.accounting().reserved().get() == scratch {
            scratch_checkpoints += 1;
        }
        scratch_checkpoints == 8
    });
    assert!(matches!(result, Err(SourceHighlightError::Canceled)));
    assert_eq!(scratch_checkpoints, 8);
    assert_eq!(budget.accounting().peak_reserved().get(), scratch);
    assert_eq!(budget.accounting().reserved().get(), 0);
}

#[test]
fn cancellation_during_one_large_token_checks_utf16_conversion() {
    let text = format!("/*{}*/", "🦀".repeat(64 * 1024));
    let scratch = span_charge(&text);
    let (owner, budget) = budget(16 * 1024 * 1024);
    let mut output_checkpoints = 0;
    let result = source_highlight_with_cancel(&text, "rust", &budget, allocation(1), owner, || {
        if budget.accounting().reserved().get() > scratch {
            output_checkpoints += 1;
        }
        output_checkpoints == 3
    });
    assert!(matches!(result, Err(SourceHighlightError::Canceled)));
    assert_eq!(output_checkpoints, 3);
    assert!(budget.accounting().peak_reserved().get() > scratch);
    assert_eq!(budget.accounting().reserved().get(), 0);
}

#[test]
fn empty_source_retains_no_token_capacity() {
    let (owner, budget) = budget(1024);
    let result = source_highlight("", "rust", &budget, allocation(1), owner).unwrap();
    assert!(result.runs.is_empty());
    assert_eq!(result.runs.capacity(), 0);
    assert_eq!(budget.accounting().reserved().get(),
        u64::try_from(size_of::<SourceHighlight>()).unwrap());
    drop(result);
    assert_eq!(budget.accounting().reserved().get(), 0);
}

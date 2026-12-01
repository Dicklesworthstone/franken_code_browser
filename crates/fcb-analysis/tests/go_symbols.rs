#![forbid(unsafe_code)]

//! Go member navigation through the shared retained-source extractor (fcb-qtb.4).
//! Code-first cases; executable qualification remains pending.
use fcb_analysis::{OutlineItemKind, symbols::{CapturedSymbols, SymbolError, SymbolLanguage}};
use fcb_core::{ArenaOwnerId, ByteLength, FileId, QueryGeneration, ResourceAllocationId,
    ResourceBudget, SourceRevision};
use fcb_source::CaptureRequest;

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(88541).unwrap() }
fn budget() -> ResourceBudget {
    ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap()
}
fn build<'a>(bytes: &'a [u8], limit: usize, budget: &ResourceBudget,
    canceled: impl FnMut() -> bool) -> Result<CapturedSymbols<'a>, SymbolError> {
    CapturedSymbols::build(bytes,
        CaptureRequest::new(FileId::new(owner(), 1).unwrap(), SourceRevision::new(owner(), 1).unwrap()).unwrap(),
        QueryGeneration::new(owner(), 1).unwrap(), SymbolLanguage::Go, None, limit,
        budget, ResourceAllocationId::new(1).unwrap(), canceled)
}
fn names<'a>(symbols: &'a CapturedSymbols<'_>) -> Vec<&'a str> {
    symbols.candidates().iter().map(|item| item.name()).collect()
}
fn encode(text: &str, encoding: usize) -> Vec<u8> {
    match encoding {
        0 | 1 => text.as_bytes().to_vec(),
        2 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        _ => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    }
}

#[test]
fn named_and_embedded_fields_keep_exact_names_parentage_and_whole_field_evidence() {
    let source = br#"package model
type (
    Packet[T any] struct {
        Left, Right T `json:"pair"`
        _ [0]byte
        *io.Reader
        Box[T]
        *pkg.Buffer[map[string]T] "wire"
        Array [4]T
        Slice []T
        Mapping map[string]func(T) (T, error)
        Input <-chan T
        Output chan<- T
        Bidirectional chan T
        Parenthesized (T)
        Callback func(v struct { Hidden T }) interface { Hidden() }
        Anonymous struct { Hidden T }
        Tagged string `
            Ghost int
            type Fake struct{}
        `
    }
    Alias = struct { Own int }
    Reference = Packet[int]
)
func (p *Packet[T]) Read() { type Local struct { Hidden int } }
"#;
    let budget = budget();
    let symbols = build(source, 64, &budget, || false).unwrap();
    assert_eq!(names(&symbols), ["Packet", "Left", "Right", "Reader", "Box", "Buffer",
        "Array", "Slice", "Mapping", "Input", "Output", "Bidirectional", "Parenthesized",
        "Callback", "Anonymous", "Tagged", "Alias", "Own", "Reference", "Read"]);
    let packet = &symbols.candidates()[0];
    assert_eq!(packet.kind(), &OutlineItemKind::Struct);
    assert_eq!(packet.parent_id(), None);
    assert_eq!(packet.depth(), 0);
    for field in &symbols.candidates()[1..16] {
        assert_eq!(field.parent_id(), Some(packet.id()));
        assert_eq!(field.depth(), 1);
        assert_eq!(field.kind(), &OutlineItemKind::Property);
        assert!(field.original_range().start() >= packet.original_range().start());
        assert!(field.original_range().end() <= packet.original_range().end());
    }
    let alias = &symbols.candidates()[16];
    assert_eq!(alias.kind(), &OutlineItemKind::TypeAlias);
    assert_eq!(symbols.candidates()[17].parent_id(), Some(alias.id()));
    // Out-of-line receiver methods remain unbound lexical candidates.
    let receiver = symbols.candidates().last().unwrap();
    assert_eq!(receiver.name(), "Read");
    assert_eq!(receiver.kind(), &OutlineItemKind::Method);
    assert_eq!(receiver.parent_id(), None);
    for (name, declaration) in [
        ("Left", "Left, Right T `json:\"pair\"`"),
        ("Right", "Left, Right T `json:\"pair\"`"),
        ("Reader", "*io.Reader"),
        ("Box", "Box[T]"),
        ("Buffer", "*pkg.Buffer[map[string]T] \"wire\""),
        ("Array", "Array [4]T"),
        ("Callback", "Callback func(v struct { Hidden T }) interface { Hidden() }"),
    ] {
        let item = symbols.candidates().iter().find(|item| item.name() == name).unwrap();
        assert_eq!(symbols.source_bytes(item.id()).unwrap(), declaration.as_bytes());
    }
    for (index, item) in symbols.candidates().iter().enumerate() {
        assert_eq!(item.id(), index as u64 + 1);
        assert_eq!(symbols.name_bytes(item.id()).unwrap().unwrap(), item.name().as_bytes());
        assert_eq!(item.evidence_level(), "heuristic-outline-candidate");
    }
    assert!(!symbols.output_limited());
}

#[test]
fn interface_methods_exclude_embedded_type_sets_results_parameters_and_comments() {
    let source = br#"package api
type Service interface {
    Read(
        input []byte,
    ) (count int, err error)
    Clone() interface { Hidden() }
    Factory() func() struct { Hidden int }
    Empty() ()
    io.Closer
    Other[int]
    ~int | ~string
    ~func() error
    interface { Nested() }
    /* Bogus() */
    _()
}
type Alias = interface { Own() error; }
var anonymous = struct { NotADeclaration int }{1}
func Real() { type Local interface { Hidden() } }
"#;
    let budget = budget();
    let symbols = build(source, 64, &budget, || false).unwrap();
    assert_eq!(names(&symbols), ["Service", "Read", "Clone", "Factory", "Empty",
        "Alias", "Own", "anonymous", "Real"]);
    for method in &symbols.candidates()[1..5] {
        assert_eq!(method.parent_id(), Some(1));
        assert_eq!(method.depth(), 1);
        assert_eq!(method.kind(), &OutlineItemKind::Method);
    }
    let own = &symbols.candidates()[6];
    assert_eq!(own.parent_id(), Some(6));
    assert_eq!(symbols.source_bytes(own.id()).unwrap(), b"Own() error;");
    let read = &symbols.candidates()[1];
    assert_eq!(read.line(), 3);
    assert_eq!(symbols.source_bytes(read.id()).unwrap(),
        b"Read(\n        input []byte,\n    ) (count int, err error)");
}

#[test]
fn member_offsets_are_original_units_for_utf8_bom_and_both_utf16_endiannesses() {
    let text = "// 😀\r\npackage model\r\ntype 数据 struct {\r\n 字段, 备用 string\r\n *包.嵌入[int]\r\n}\r\ntype 服务 interface {\r\n 读取(value []byte) error\r\n}\r\n";
    for encoding in 0..4 {
        let prefix = if encoding == 0 { "" } else { "\u{feff}" };
        let source = encode(&format!("{prefix}{text}"), encoding);
        let budget = budget();
        let symbols = build(&source, 64, &budget, || false).unwrap();
        assert_eq!(names(&symbols), ["数据", "字段", "备用", "嵌入", "服务", "读取"]);
        for (name, line, declaration) in [
            ("字段", 4, "字段, 备用 string"),
            ("备用", 4, "字段, 备用 string"),
            ("嵌入", 5, "*包.嵌入[int]"),
            ("读取", 8, "读取(value []byte) error"),
        ] {
            let item = symbols.candidates().iter().find(|item| item.name() == name).unwrap();
            assert_eq!(item.line(), line);
            assert_eq!(symbols.name_bytes(item.id()).unwrap().unwrap(), encode(name, encoding));
            assert_eq!(symbols.source_bytes(item.id()).unwrap(), encode(declaration, encoding));
            let expected = encode(&format!("{prefix}{}", &text[..text.find(name).unwrap()]), encoding).len();
            assert_eq!(item.name_range().unwrap().start().get(), expected as u64);
            let (start, end) = item.name_range().unwrap().as_usize_bounds().unwrap();
            assert_eq!(&source[start..end], encode(name, encoding));
        }
    }
}

#[test]
fn malformed_member_shapes_do_not_borrow_names_or_skip_following_members() {
    let source = br#"type _ struct { Hidden int }
type Record struct {
    Broken = 1
    **Pointer
    pkg.Type.Extra
    NoValue map[string]
    NoSignature func
    DuplicateTag "tag" "extra"
    Rune 'x'
    Good int /*
    */ Next string
}
type Interface interface {
    Broken[T any]() error
    Body() { Fake() }
    Good() error /*
    */ Next()
}
"#;
    let budget = budget();
    let symbols = build(source, 64, &budget, || false).unwrap();
    assert_eq!(names(&symbols), ["Record", "Good", "Next", "Interface", "Good", "Next"]);
    assert_eq!(symbols.candidates()[1].parent_id(), Some(1));
    assert_eq!(symbols.candidates()[2].parent_id(), Some(1));
    assert_eq!(symbols.candidates()[4].parent_id(), Some(4));
    assert_eq!(symbols.candidates()[5].parent_id(), Some(4));
}

#[test]
fn member_caps_count_only_retained_nonblank_names_and_never_orphan_children() {
    let source = b"type _ struct { Hidden int }; type Record struct { _ [0]byte; Left, Right int; *pkg.Embedded }";
    let budget = budget();
    let exact = build(source, 4, &budget, || false).unwrap();
    assert_eq!(names(&exact), ["Record", "Left", "Right", "Embedded"]);
    assert!(!exact.output_limited());
    drop(exact);
    for limit in 1..4 {
        let limited = build(source, limit, &budget, || false).unwrap();
        assert_eq!(limited.candidates().len(), limit);
        assert!(limited.output_limited());
        assert!(limited.candidates()[1..].iter().all(|item| item.parent_id() == Some(1)));
        drop(limited);
        assert_eq!(budget.accounting().reserved().get(), 0);
    }
    let source = b"type First struct{}; type Hidden struct { Missing int }";
    let limited = build(source, 1, &budget, || false).unwrap();
    assert_eq!(names(&limited), ["First"]);
    assert!(limited.output_limited());
}

#[test]
fn sequential_members_do_not_consume_nesting_budget_and_cancellation_releases_every_lease() {
    let mut source = String::from("type Record struct {\n");
    for index in 0..256 { source.push_str(&format!("Field{index} map[string]func() struct{{ Hidden int }}\n")); }
    source.push_str("}\n");
    let budget = budget();
    let symbols = build(source.as_bytes(), 512, &budget, || false).unwrap();
    assert_eq!(symbols.candidates().len(), 257);
    assert!(symbols.candidates()[1..].iter().all(|item| item.parent_id() == Some(1) && item.depth() == 1));
    assert!(!symbols.output_limited());
    drop(symbols);
    let source = b"type Record struct { Left, Right int; *pkg.Box[int] }; type Service interface { Read() error }";
    let mut total = 0;
    let symbols = build(source, 64, &budget, || { total += 1; false }).unwrap();
    assert_eq!(names(&symbols), ["Record", "Left", "Right", "Box", "Service", "Read"]);
    drop(symbols);
    assert!(total > 0);
    for cancel_at in 1..=total {
        let mut seen = 0;
        let result = build(source, 64, &budget, || { seen += 1; seen == cancel_at });
        assert!(matches!(result, Err(SymbolError::Canceled)), "checkpoint {cancel_at}");
        assert_eq!(budget.accounting().reserved().get(), 0);
    }
}

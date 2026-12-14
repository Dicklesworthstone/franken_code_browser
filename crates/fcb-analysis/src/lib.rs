#![forbid(unsafe_code)]

//! Source-specific structural outlines, facts, and analysis coordination (FCB-030.A).
//!
//! Provides language-scoped structural outline extraction with exact evidence
//! spans, hierarchical nesting, line-block fallback for unsupported or uncolored
//! languages, and fact capability boundary enforcement ensuring highlighters and
//! heuristic candidates never masquerade as proven compiler semantics.

mod source_map;

pub mod comparison;
pub mod extractor;
pub mod facts;
pub mod inspector;
pub mod outline;
/// Bounded navigation candidates with validated original-source coordinates.
pub mod symbols;
/// Exact whole-token occurrences, explicitly not compiler reference resolution.
pub mod references;
/// Lexical import evidence and explicit closed-catalog navigation candidates.
pub mod imports;
/// Lexical delimiter navigation over one complete, exactly mapped capture.
pub mod delimiters;

pub use comparison::{CaptureComparison, ComparisonError, ComparisonLimits, ComparisonQuality,
    ComparisonRelation, ComparisonStats, Correspondence, CorrespondenceKind, ObservedComparison};
pub use extractor::{ExtractorLimits, OutlineExtractor};
pub use facts::{FactAuditError, FactAuditor, SourceFact, SourceFactKind};
pub use inspector::{
    CountMetric, HeuristicFact, IndexingStatus, InspectorError, InspectorFacts,
    InspectorFactsBuilder, NearbyDocSnippet, OutlineSummary, RelationshipEdge, RelationshipKind,
};
pub use outline::{
    CapabilityLevel, OutlineEvidence, OutlineItem, OutlineItemKind, OutlineStatus, SourceOutline,
};

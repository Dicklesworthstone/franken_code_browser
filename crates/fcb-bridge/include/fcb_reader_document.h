#ifndef FCB_READER_DOCUMENT_H
#define FCB_READER_DOCUMENT_H
#include <stdint.h>
#include "fcb_reader_sessions.h"
#ifdef __cplusplus
extern "C" {
#endif

/* Retained Markdown on an existing OPEN reader, including a captured atlas hit.
 * Every call is synchronous HOST-WORKER work. Preparation/reflow calls the shared
 * FrankenMarkdown engine; viewport/heading/copy/navigation calls reuse its output.
 * Ordinary document/layout calls do no source or asset I/O. Only the explicit
 * local-image authorization/read calls below may open current files. No external
 * URL is fetched. Link
 * activation below navigates only the same captured document's qualified anchors.
 * No native font shaping, glyph-exact mapping or actual presentation is claimed.
 * Returned JSON uses fcb.reader-session/1. Check status; non-null can be an error.
 * Null means panic/marshaling refusal. Free each non-null string exactly once with
 * fcb_free_string, independently of reader lifetime. All integer JSON fields are
 * canonical decimal STRINGS. Existing reader cancel/close/ownership rules apply.
 */

/* Fresh independent document generation for each admitted prepare/reflow/clear.
 * Equal text-query and outline generations do not name this document's layout.
 * Failed/canceled preparation preserves the last accepted document and source.
 * Limits: width_columns 4..512; max_source_bytes 0..262144 (UTF-8, optional BOM);
 * max_flow_lines/max_flow_items 1..32768; max_blocks 1..8192. Zero source allowance
 * admits only an empty capture. These limits cannot bypass memory admission.
 * Defaults: 100, 65536, 8192, 8192, 4096. Unsupported UTF-16/malformed source is an
 * explicit preview refusal, not an empty document; the ordinary reader still works.
 * Returns the first <=64 flow rows and <=64 headings only after complete layout.
 * Reflow reparses the bounded retained source. Keep the old preview until success;
 * then restore place with an ORIGINAL source anchor, not an old rendered offset.
 */
char *fcb_reader_document(uint64_t handle, uint64_t generation,
    uint64_t width_columns, uint64_t max_source_bytes, uint64_t max_flow_lines,
    uint64_t max_flow_items, uint64_t max_blocks);

/* First is zero-based logical flow row/heading offset; count is 1..128. EOF is
 * a valid empty page. next_flow_line/next_heading are pagination, not incomplete
 * source coverage. Headings contain canonical upstream slugs and source regions.
 * Rows contain global rendered UTF-8 ranges and enclosing original regions;
 * rendered row ranges can include separators omitted from their trimmed text.
 */
char *fcb_reader_document_window(uint64_t handle, uint64_t generation,
    uint64_t first, uint64_t count);

/* Stateless Find in the retained upstream logical rendered text.
 * needle is case-sensitive literal UTF-8, 1..1024 bytes; overlapping matches
 * are counted. The pointer is readable through NUL, or through 1025 bytes
 * when there is no terminator within the payload bound; it is never retained.
 * first is a zero-based occurrence ordinal and count is 1..128. Each page
 * replays at most 16 MiB of already rendered UTF-8, retaining only that page.
 * No source I/O, reparsing, layout replacement, or document-sized hit table.
 *
 * "document-find" echoes needle and document_generation with the ordinary
 * document summary. search_domain="rendered-text-utf8", case_sensitive=true,
 * normalization="exact", overlapping=true, max_scan_bytes="16777216".
 * scanned_rendered_bytes equals rendered_utf8_bytes; match_count_complete=true
 * on success. first_match, matches_seen and nullable next_match describe the
 * result page. matches[] carries one-based match_id, rendered_utf8_range and
 * first_flow_line. This is containing/next flow-row context; trailing layout
 * separators use the last row. With zero flow rows, first_flow_line=0 names
 * the valid empty window, not a fabricated row. first==matches_seen is a
 * valid empty terminal result page.
 *
 * Callers fence their own query/job token and exact needle before accepting a
 * reply. Reflow/clear invalidates old document generations. Use the ordinary
 * document window at first_flow_line to navigate; these are neither original
 * source offsets nor glyph-exact highlight coordinates. Original-source
 * actions still require the separate document_source provenance audit.
 */
char *fcb_reader_document_find(uint64_t handle, uint64_t generation,
                               const char *needle, uint64_t first, uint64_t count);

/* Optional native drawing packet for an already accepted logical document.
 * FrankenMarkdown owns styles, wrapping, table/list geometry and glyph shaping;
 * the native consumer draws exact bundled-face glyph IDs without reshaping.
 * Logical flow rows/rendered byte offsets remain a separate, unchanged model.
 * Width is 160..4096 points and is immutable for this document generation.
 * A different width requires logical reflow and its fresh generation first.
 * Rich preparation failures preserve the logical preview and captured source.
 * The bounded simple-script font profile can refuse unsupported writing systems;
 * DOCUMENT_DISPLAY_SHAPING_UNSUPPORTED is an explicit logical-preview fallback.
 * Current cap: 64KiB source, 8192 items, 131072 glyphs, 4096 glyphs per run,
 * six exact font faces and 8MiB total font bytes. Layout does not load assets.
 * Math/diagrams can remain upstream text. Image slots may be filled separately
 * through the explicit local-image API below; upstream layout stays unchanged.
 * Source ranges are optional qualified enclosing AST blocks, never glyph ranges.
 * Geometry/font sizes are finite JSON NUMBERS; identities/counts are STRINGS.
 * Prepare returns the first <=64 items, with page and font inventory metadata.
 */
char *fcb_reader_document_display(uint64_t handle, uint64_t generation,
    uint64_t width_points);

/* First is the zero-based retained display-item index, count is 1..128.
 * At most 16384 glyphs are returned, without splitting any run. Follow the
 * actual next_display_item, which can precede first+count. EOF is empty.
 * Text bounds are upstream line boxes. Glyph x/y are relative to their baseline
 * with typographic positive-up y. Align the exact face metrics within the box;
 * do not perform platform shaping, line wrapping or font substitution.
 */
char *fcb_reader_document_display_page(uint64_t handle, uint64_t generation,
    uint64_t first, uint64_t count);

/* Original captured source anchor -> first item of its verified enclosing AST
 * block, count 1..128. Requires qualified source ranges; missing/unqualified,
 * whitespace gaps, BOM bytes, interior UTF-8 positions and stale identities
 * fail explicitly. Original EOF returns the empty end page. Includes the exact
 * original_anchor in the response; no logical-row percentage conversion occurs.
 */
char *fcb_reader_document_display_from_source(uint64_t handle, uint64_t generation,
    uint64_t original_offset, uint64_t count);

/* Exact immutable font face bytes in bounded hex chunks, not a filesystem path.
 * font_index is local to this display's contiguous inventory; offset is a byte
 * offset, count is 1..65536. Follow next_font_offset; EOF is an empty chunk.
 * Reflow/clear/cancel/close revoke obsolete delivery under existing reader rules.
 */
char *fcb_reader_document_display_font(uint64_t handle, uint64_t generation,
    uint64_t font_index, uint64_t offset, uint64_t count);

/* Materialize a nonempty selection from ONE Styled text item on the reader
 * worker. start/end are half-open UTF-8 byte offsets within that item's text,
 * at the exact cluster boundaries delivered by display_page. They are neither
 * logical document rendered offsets nor original Markdown offsets. Width must
 * equal the immutable accepted width for this document generation. Non-text
 * items, cluster interiors, stale identities and out-of-range inputs fail.
 *
 * mode 0: exact selected rendered text (copy_domain "styled-run-utf8"). This
 * remains available when the source map is unqualified. mode 1: exact original
 * bytes of the explicitly enclosing Markdown block as original_hex. mode 2:
 * decoded enclosing Markdown text plus original_hex. Modes 1/2 require qualified
 * enclosing-block provenance; they never claim inline/glyph-exact source text.
 * Cross-item selections are not supported: drawing order does not establish
 * textual reading order or authorize invented separators. All modes are bounded
 * by the retained-reader copy limits and preserve the existing capture/layout.
 *
 * The receipt echoes generation, width, item_index, display_text_range and
 * display_utf16_range with selection_scope "single-display-text-run". Validate
 * these against the still-accepted native selection before clipboard publication.
 * This call returns an owned response; it never changes the system clipboard.
 */
char *fcb_reader_document_display_copy(uint64_t handle, uint64_t generation,
    uint64_t width_points, uint64_t item_index, uint64_t start, uint64_t end, uint8_t mode);

/* Optional CURRENT local-image access, separate from retained Markdown layout.
 * root is a current host-granted absolute UTF-8 folder, NUL-terminated, 1..16384
 * bytes. source_relative is 1..16384 raw native path bytes, without NUL; this is
 * the selected Markdown path relative to root, never an escaped display label.
 * Inputs remain readable/immutable through return. The host must retain its
 * native root grant until all calls and reader retirement drain. This API does
 * not acquire native access from stored paths.
 *
 * The host verifies the current source's complete bounded bytes against the
 * retained capture before authorizing any image. A changed source is refused.
 * Authorization is bound to reader/capture/document generation and this exact
 * root/path. Repeating the same accepted grant reuses it; replacement requires a
 * fresh document generation. Reflow/clear drops authority and encoded images.
 * The first successful call reports its source verification reads honestly;
 * ordinary layout/prepare/chunk calls never claim those reads as retained I/O.
 *
 * Root/path checks use the host's current no-follow source policy. They reject
 * symlink components and observed identity changes; hostile ancestor replacement
 * between pathname checks is not an atomic descriptor-root confinement claim.
 */
char *fcb_reader_document_images_authorize(uint64_t handle, uint64_t generation,
    const char *root, const uint8_t *source_relative, uint64_t source_relative_length);

/* Select the upstream image occurrence by BOTH display item and request_id.
 * Destination text comes from the accepted shared-engine display list; callers
 * cannot substitute a path/URL. Only relative PNG/JPEG file bytes under the
 * explicit root are admitted. Network URLs, absolute/escaping paths, special
 * files, unsupported formats and missing grants fail without a silent fetch.
 *
 * Max encoded image 4MiB; retained cache 8MiB and 16 images per document.
 * The response includes the first <=65536 bytes as hex, content SHA-256, exact
 * image target/destination, root/source identity, total bytes and next offset.
 * Signature detection is not decoding or validity proof: decoded=false. The
 * native host must enforce image dimensions/frame/pixel budgets on a worker.
 * A successful repeated prepare reuses immutable bytes, even if disk changes.
 */
char *fcb_reader_document_image_prepare(uint64_t handle, uint64_t generation,
    uint64_t item_index, uint64_t request_id);

/* Read only the admitted immutable encoded image; no source or image file I/O.
 * offset is an encoded byte offset, count 1..65536. EOF is an empty chunk.
 * Every receipt echoes capture, generation, item/request, destination, total
 * length and content digest. Never combine chunks from differing receipts.
 * Existing reader cancel/close rules revoke late delivery without inventing a
 * rollback for work already accepted by the host.
 */
char *fcb_reader_document_image_chunk(uint64_t handle, uint64_t generation,
    uint64_t item_index, uint64_t request_id, uint64_t offset, uint64_t count);

char *fcb_reader_document_headings(uint64_t handle, uint64_t generation,
    uint64_t first, uint64_t count);

/* Prepare a bounded inventory of parsed link occurrences on the accepted
 * document generation. max_links is 0..4096; zero retains no rows but reports
 * observed links honestly. Parsing uses the existing captured source and shared
 * Markdown engine on a host worker, never a native view/update callback.
 * Failed/canceled preparation preserves the previous accepted inventory.
 * Successful document reflow/clear invalidates the old link inventory.
 * Returns the first <=64 retained links. Evidence covers the WHOLE original
 * captured document, not a link token, inline hit region, or enclosing block.
 * Destinations are parser-decoded URL text, not literal source-token bytes.
 */
char *fcb_reader_document_links_prepare(uint64_t handle, uint64_t generation,
    uint64_t max_links);

/* Page the retained inventory without parsing or source I/O. first is a
 * zero-based retained-row offset, count is 1..128. Occurrence IDs are distinct
 * from paging offsets and can have gaps when a destination exceeds its bound.
 */
char *fcb_reader_document_links(uint64_t handle, uint64_t generation,
    uint64_t first, uint64_t count);

/* Resolve one retained occurrence under its current document generation.
 * count is 1..128 flow rows. Same-document fragments use canonical heading
 * identities and the existing provenance qualification before navigation.
 * Local/external/unsupported destinations are explicit inert outcomes; this
 * service never obtains filesystem or network authority from a reader label.
 * Missing/invalid/stale targets cannot silently become a jump to offset zero.
 */
char *fcb_reader_document_link(uint64_t handle, uint64_t generation,
    uint64_t link_id, uint64_t count);

/* slug is null or valid NUL-terminated UTF-8, stable throughout this call.
 * Null/empty/unknown or >4096-byte slugs are refused. Pass the literal canonical
 * slug from this generation, without leading '#' or URL decoding. count 1..128.
 */
char *fcb_reader_document_heading(uint64_t handle, uint64_t generation,
    const char *slug, uint64_t count);

/* Original-byte source/search anchor -> first flow row of its enclosing region.
 * This is not an exact glyph/column. Unmapped bytes, BOM bytes and interior UTF-8
 * positions are refused; original EOF maps to the empty document window.
 */
char *fcb_reader_document_from_source(uint64_t handle, uint64_t generation,
    uint64_t original_offset, uint64_t count);

/* Preview selection -> original enclosing Markdown, with ordinary reader context
 * and an exact original-byte/decoded-source selection round trip. Start/end are
 * global rendered UTF-8 BYTES in this generation, not glyph/UTF-16/source offsets.
 * Nonempty range <=262144 bytes; context 0..16384. Selection is explicitly in the
 * document namespace and describes enclosing source, not per-glyph provenance.
 */
char *fcb_reader_document_source(uint64_t handle, uint64_t generation,
    uint64_t rendered_start, uint64_t rendered_end, uint64_t context_bytes);

/* Explicit copy DATA, never a native clipboard write or export file operation.
 * Mode 0 returns selected rendered UTF-8 text. Mode 1 returns the enclosing
 * original Markdown bytes as hex, including syntax and possibly other text.
 * Mode 2 returns the decoded enclosing Markdown as text with its exact original hex.
 * Other modes are refused. Nonempty range <=262144 bytes; same offset domain as
 * document_source. Never silently truncates. Old layout generations are rejected.
 */
char *fcb_reader_document_copy(uint64_t handle, uint64_t generation,
    uint64_t rendered_start, uint64_t rendered_end, uint8_t mode);

/* Drop derived preview only on a worker. Source, search and outline survive.
 * A post-acceptance cancellation may suppress delivery without rolling it back;
 * fcb_reader_info reports accepted_document_generation for reconciliation.
 */
char *fcb_reader_document_clear(uint64_t handle, uint64_t generation);

#ifdef __cplusplus
}
#endif
#endif

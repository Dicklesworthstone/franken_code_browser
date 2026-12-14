/* Pointer/length/allocation fixture for the actual Swift reader bridge.
 * This is not a substitute for the Rust supplied-reader integration tests. */
#include "../../../../crates/fcb-bridge/include/fcb_reader_supplied.h"
#include "../../../../crates/fcb-bridge/include/fcb_reader_comparison.h"
#include "../../../../crates/fcb-bridge/include/fcb_reader_references.h"
#include "../../../../crates/fcb-bridge/include/fcb_reader_sessions.h"
#include <assert.h>
#include <stdlib.h>
#include <string.h>

static const uint64_t fixture_handle = UINT64_C(18446744073709551500);
static const uint8_t original[] = {0xef, 0xbb, 0xbf, 'a', 'b', 'c', 0, 'e', 0xcc, 0x81, '\r', '\n'};
static uint32_t calls, allocated, freed;
static int32_t mode;
void supplied_fixture_reset(void) { calls = allocated = freed = 0; mode = 0; }
void supplied_fixture_mode(int32_t value) { mode = value; }
uint32_t supplied_fixture_calls(void) { return calls; }
uint32_t supplied_fixture_live(void) { return allocated - freed; }
uint64_t fcb_reader_create(void) { return fixture_handle; }
char *fcb_reader_open_bytes(uint64_t handle, const char *label, const uint8_t *bytes, uint64_t length) {
    assert(handle == fixture_handle && label && !strcmp(label, "/project/e\xcc\x81.md"));
    if (mode == 1) { assert(length == 0); }
    else { assert(bytes && length == sizeof(original) && !memcmp(bytes, original, sizeof(original))); }
    ++calls;
    if (mode == 2) return NULL;
    char *result = strdup("{\"fixture\":true}");
    assert(result); ++allocated; return result;
}
char *fcb_reader_open(uint64_t handle, const char *path, uint64_t length) {
    (void)handle; (void)path; (void)length;
    assert(0 && "supplied reader must not live-open"); return NULL;
}
char *fcb_reader_open_project_file(uint64_t handle, const char *root,
    const char *relative, uint64_t length) {
    assert(handle == fixture_handle && !strcmp(root, "/project"));
    assert(!strcmp(relative, "guides/e\xcc\x81.md") && length == 4096);
    ++calls;
    char *result = strdup("{\"scoped\":true}");
    assert(result); ++allocated; return result;
}
char *fcb_reader_window(uint64_t handle, uint64_t offset, uint64_t length) {
    (void)handle; (void)offset; (void)length; return NULL;
}
char *fcb_reader_lines(uint64_t handle, uint64_t first, uint64_t count, uint64_t length) {
    (void)handle; (void)first; (void)count; (void)length; return NULL;
}
char *fcb_reader_position(uint64_t handle, uint64_t line, uint64_t column,
    uint64_t kind, uint64_t length) {
    assert(handle == fixture_handle && line == UINT64_MAX && column == UINT64_MAX - 1);
    assert(kind >= 1 && kind <= 3 && length == UINT64_C(262144));
    ++calls;
    char *result = strdup("{\"position_fixture\":true}");
    assert(result); ++allocated; return result;
}
char *fcb_reader_fork(uint64_t source, uint64_t destination) {
    (void)source; (void)destination; return NULL;
}
char *fcb_reader_compare(uint64_t before, uint64_t after, uint64_t generation,
    uint64_t edits, uint64_t work) {
    assert(before == fixture_handle && after == fixture_handle - 1);
    assert(generation == UINT64_MAX && edits == 512 && work == UINT64_C(67108864));
    ++calls;
    char *result = strdup("{\"comparison_fixture\":true}");
    assert(result); ++allocated; return result;
}
static char *reference_reply(const char *json) {
    ++calls;
    if (mode == 2) return NULL;
    char *result;
    if (mode == 3) { result = strdup("{\"invalid_utf8\":\"\xff\"}"); }
    else if (mode == 4) {
        const size_t length = 4 * 1024 * 1024 + 1;
        result = malloc(length + 1); assert(result);
        memset(result, 'x', length); result[length] = 0;
    } else { result = strdup(mode == 5 ? "" : json); }
    assert(result); ++allocated; return result;
}
char *fcb_reader_compare_ranges(uint64_t before, uint64_t after, uint64_t generation,
    uint64_t before_start, uint64_t before_end, uint64_t after_start, uint64_t after_end,
    uint64_t edits, uint64_t work) {
    /* Full-width transport checks intentionally exceed admitted source ranges. */
    assert(before == fixture_handle && after == fixture_handle - 1 && generation == UINT64_MAX);
    assert(before_start == UINT64_MAX - 10 && before_end == UINT64_MAX - 5);
    assert(after_start == UINT64_MAX - 4 && after_end == UINT64_MAX);
    assert(edits == 512 && work == UINT64_C(67108864));
    return reference_reply("{\"range_comparison_fixture\":true}");
}
char *fcb_reader_matching_delimiter(uint64_t handle, uint64_t start, uint64_t end) {
    /* Check transport width independently of the retained source admission. */
    assert(handle == fixture_handle && start == UINT64_MAX - 2 && end == UINT64_MAX - 1);
    return reference_reply("{\"delimiter_fixture\":true}");
}
char *fcb_reader_enclosing_block(uint64_t handle, uint64_t start, uint64_t end) {
    assert(handle == fixture_handle && start == UINT64_MAX - 3 && end == UINT64_MAX);
    return reference_reply("{\"enclosing_fixture\":true}");
}
char *fcb_reader_references(uint64_t handle, uint64_t generation,
    const char *name, uint64_t max_items) {
    assert(handle == fixture_handle && generation == UINT64_MAX);
    assert(name && !strcmp(name, "e\xcc\x81") && max_items == UINT64_C(4096));
    return reference_reply("{\"references_fixture\":true}");
}
char *fcb_reader_references_window(uint64_t handle, uint64_t generation,
    const char *name, uint64_t max_items, uint64_t count_all_matches, uint64_t result_offset) {
    assert(handle == fixture_handle && generation == UINT64_MAX);
    assert(name && !strcmp(name, "e\xcc\x81") && max_items == UINT64_C(4096));
    assert(count_all_matches <= 1);
    assert(result_offset == UINT64_MAX - (count_all_matches ? 4 : 5));
    return reference_reply("{\"reference_window_fixture\":true}");
}
char *fcb_reader_references_window_matching(uint64_t handle, uint64_t generation,
    const char *name, uint64_t max_items, uint64_t case_sensitive,
    uint64_t count_all_matches, uint64_t result_offset) {
    assert(handle == fixture_handle && generation == UINT64_MAX);
    assert(name && !strcmp(name, "\xc4\xb0") && max_items == UINT64_C(4096));
    assert(case_sensitive <= 1 && count_all_matches <= 1);
    assert(result_offset == UINT64_MAX - (case_sensitive ? 6 : 8) - (count_all_matches ? 0 : 1));
    return reference_reply("{\"reference_matching_window_fixture\":true}");
}
char *fcb_reader_reference_page(uint64_t handle, uint64_t generation,
    uint64_t start, uint64_t limit) {
    /* Deliberately outside admission bounds: only full-width ABI preservation
     * is exercised here; production host range validation is tested in Rust. */
    assert(handle == fixture_handle && generation == UINT64_MAX);
    assert(start == UINT64_MAX - 2 && limit == UINT64_C(128));
    return reference_reply("{\"reference_page_fixture\":true}");
}
char *fcb_reader_reference(uint64_t handle, uint64_t generation,
    uint64_t reference_id, uint64_t context_bytes) {
    assert(handle == fixture_handle && generation == UINT64_MAX);
    assert(reference_id == UINT64_MAX - 3 && context_bytes == UINT64_C(2048));
    return reference_reply("{\"reference_fixture\":true}");
}
char *fcb_reader_resolve_selection(uint64_t handle, uint64_t window_start,
    uint64_t window_end, uint64_t utf8_start, uint64_t utf8_end) {
    (void)handle; (void)window_start; (void)window_end; (void)utf8_start; (void)utf8_end;
    assert(0 && "supplied-reader fixture must not resolve a native text selection");
    return NULL;
}
char *fcb_reader_identifier_at_caret(uint64_t handle, uint64_t window_start,
    uint64_t window_end, uint64_t utf8_caret) {
    (void)handle; (void)window_start; (void)window_end; (void)utf8_caret;
    assert(0 && "supplied-reader fixture must not resolve an identifier");
    return NULL;
}
uint8_t fcb_reader_cancel(uint64_t handle) { assert(handle == fixture_handle); return 1; }
uint8_t fcb_reader_close(uint64_t handle) { assert(handle == fixture_handle); return 1; }
void fcb_free_string(char *pointer) { if (pointer) { ++freed; free(pointer); } }

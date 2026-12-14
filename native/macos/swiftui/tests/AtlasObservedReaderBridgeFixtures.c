/* Injected ABI/allocation fixture for the production Swift transport. This
 * does not open a file, decode source, or establish range-reader correctness. */
#include "../../../../crates/fcb-bridge/include/fcb_observed_reader.h"
#include <assert.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

enum { CREATE, OPEN, INFO, WINDOW, RETAINED, COPY, CANCEL, CLOSE, POLLS, FIND, HIT, OBSERVE_HIT, LINES, COUNTED_FIND,
    MATCHING_FIND, MATCHING_COUNTED, OCCURRENCES_FIND, OCCURRENCES_COUNTED, RESOLVE_SELECTION, OPEN_FILE,
    PAGED_FIND, PAGED_COUNTED, PAGED_LOWERCASE, PAGED_OCCURRENCES,
    EXPRESSION_FIND, EXPRESSION_COUNTED, EXPRESSION_LOWERCASE, PAGED_EXPRESSION, SEARCH_EXCERPT, POSITION, OCCURRENCES_LOWERCASE, TAIL,
    RAW_FIND, RAW_COUNTED, RAW_PAGED, REGEX_FIND, REGEX_COUNTED, REGEX_PAGED, COMPARE_RANGES, COUNTERS };
static uint32_t counts[COUNTERS], allocations, frees, encoding_bits, position_kind_bits;
static uint64_t regex_work;
static int32_t mode;
static char *owned;
static const uint64_t handle_value = UINT64_C(0xfedcba9876543210);
static const uint64_t offset_value = UINT64_C(0x0020000100000047);
static const uint64_t observation_value = UINT64_C(0x8000000100000007);
static const char expression_query[] = "\"exact \xc3\xa9\xf0\x9f\x98\x80\" required -excluded";
static const char regex_pattern[] = "(?:exact_\xc3\xa9){1,2}\\b";
extern void observed_reader_fixture_cancel(void *context);

void observed_reader_fixture_reset(void) {
    assert(owned == NULL && allocations == frees);
    memset(counts, 0, sizeof(counts)); allocations = frees = encoding_bits = position_kind_bits = 0; mode = 0; regex_work = 0;
}
void observed_reader_fixture_mode(int32_t value) { mode = value; }
uint32_t observed_reader_fixture_count(uint32_t kind) { assert(kind < COUNTERS); return counts[kind]; }
uint32_t observed_reader_fixture_allocations(void) { return allocations; }
uint32_t observed_reader_fixture_frees(void) { return frees; }
uint32_t observed_reader_fixture_encodings(void) { return encoding_bits; }
uint32_t observed_reader_fixture_position_kinds(void) { return position_kind_bits; }
uint64_t observed_reader_fixture_regex_work(void) { return regex_work; }

static void poll_context(fcb_observed_reader_poll poll, void *context) {
    assert(poll != NULL && context != NULL);
    ++counts[POLLS]; assert(poll(context) == 0);
    if (mode == 4 || mode == 5) {
        observed_reader_fixture_cancel(context);
        ++counts[POLLS]; assert(poll(context) != 0);
    }
}
static char *response(void) {
    assert(owned == NULL);
    if (mode == 1 || mode == 5) return NULL;
    if (mode == 2) {
        owned = malloc(2); assert(owned != NULL); owned[0] = (char)255; owned[1] = 0;
    } else if (mode == 3) {
        size_t length = 8 * 1024 * 1024 + 1;
        owned = malloc(length + 1); assert(owned != NULL);
        memset(owned, 'x', length); owned[length] = 0;
    } else {
        static const char value[] = "{\"bridge_fixture\":\"observed-range\"}";
        owned = malloc(sizeof(value)); assert(owned != NULL); memcpy(owned, value, sizeof(value));
    }
    ++allocations; return owned;
}

uint64_t fcb_observed_reader_create(void) { ++counts[CREATE]; return mode == 6 ? 0 : handle_value; }
char *fcb_observed_reader_open(uint64_t handle, const char *root, const char *relative_hex,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && root != NULL && relative_hex != NULL);
    assert(strcmp(root, "/repo-\xc3\xa9") == 0);
    assert(strcmp(relative_hex, "7372632fff5c220a2e7273") == 0);
    ++counts[OPEN]; poll_context(poll, context);
    /* Both borrowed C strings must remain valid throughout callback execution. */
    assert(strcmp(root, "/repo-\xc3\xa9") == 0);
    assert(strcmp(relative_hex, "7372632fff5c220a2e7273") == 0);
    return response();
}
char *fcb_observed_reader_open_file(uint64_t handle, const char *absolute_hex,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && absolute_hex != NULL);
    assert(strcmp(absolute_hex, "2f7265706f2dc3a92f7372632fff5c220a2e7273") == 0);
    ++counts[OPEN_FILE]; poll_context(poll, context);
    /* The exact raw pathname stays live while the poll callback runs. */
    assert(strcmp(absolute_hex, "2f7265706f2dc3a92f7372632fff5c220a2e7273") == 0);
    return response();
}
char *fcb_observed_reader_info(uint64_t handle) {
    assert(handle == handle_value); ++counts[INFO]; return response();
}
char *fcb_observed_reader_window(uint64_t handle, uint64_t offset, uint64_t bytes,
    uint64_t encoding, fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && offset == offset_value && bytes == 65536);
    assert(encoding >= 1 && encoding <= 3);
    encoding_bits |= 1u << (unsigned)encoding;
    ++counts[WINDOW]; poll_context(poll, context); return response();
}
char *fcb_observed_reader_tail(uint64_t handle, uint64_t bytes, uint64_t encoding,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && bytes == 65536 && encoding >= 1 && encoding <= 3);
    ++counts[TAIL]; poll_context(poll, context); return response();
}
char *fcb_observed_reader_lines(uint64_t handle, uint64_t first_line, uint64_t lines,
    uint64_t max_bytes, uint64_t max_scan_bytes, uint64_t encoding,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && first_line == offset_value && lines == 4096);
    assert(max_bytes == 65536 && max_scan_bytes == UINT64_C(4294967296));
    assert(encoding >= 1 && encoding <= 3);
    encoding_bits |= 1u << (unsigned)encoding;
    ++counts[LINES]; poll_context(poll, context); return response();
}
char *fcb_observed_reader_position(uint64_t handle, uint64_t line, uint64_t column, uint64_t kind,
    uint64_t max_bytes, uint64_t max_scan_bytes, uint64_t encoding,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && line == offset_value && column == observation_value);
    assert(kind >= 1 && kind <= 3 && encoding >= 1 && encoding <= 3);
    assert(max_bytes == 65536 && max_scan_bytes == UINT64_C(4294967296));
    position_kind_bits |= 1u << (unsigned)kind;
    encoding_bits |= 1u << (unsigned)encoding;
    ++counts[POSITION]; poll_context(poll, context); return response();
}
char *fcb_observed_reader_retained(uint64_t handle, uint64_t observation) {
    assert(handle == handle_value && observation == observation_value);
    ++counts[RETAINED]; return response();
}
char *fcb_observed_reader_copy(uint64_t handle, uint64_t observation, uint64_t start, uint64_t end) {
    assert(handle == handle_value && observation == observation_value);
    assert(start == offset_value + 3 && end == offset_value + 17);
    ++counts[COPY]; return response();
}
char *fcb_observed_reader_resolve_selection(uint64_t handle, uint64_t observation,
    uint64_t utf8_start, uint64_t utf8_end) {
    assert(handle == handle_value && observation == observation_value);
    assert(utf8_start == offset_value + 3 && utf8_end == offset_value + 17);
    ++counts[RESOLVE_SELECTION]; return response();
}
char *fcb_observed_reader_find_mode(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t encoding, uint64_t search_mode, uint64_t case_sensitive, uint64_t count_all_matches,
    uint64_t max_matches, uint64_t max_scan_bytes, fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && generation == observation_value);
    assert((search_mode == 1 || search_mode == 2) && case_sensitive <= 1 && count_all_matches <= 1);
    const char *expected = search_mode == 2 ? expression_query : "exact_\xc3\xa9";
    assert(needle != NULL && strcmp(needle, expected) == 0);
    assert(encoding >= 1 && encoding <= 3 && max_matches == 256 && max_scan_bytes == UINT64_C(4294967296));
    if (search_mode == 1) {
        ++counts[OCCURRENCES_FIND]; counts[OCCURRENCES_COUNTED] += (uint32_t)count_all_matches;
        counts[OCCURRENCES_LOWERCASE] += case_sensitive == 0;
    } else {
        ++counts[EXPRESSION_FIND]; counts[EXPRESSION_COUNTED] += (uint32_t)count_all_matches;
        counts[EXPRESSION_LOWERCASE] += case_sensitive == 0;
    }
    encoding_bits |= 1u << (unsigned)encoding;
    poll_context(poll, context);
    assert(strcmp(needle, expected) == 0);
    return response();
}
char *fcb_observed_reader_find(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t encoding, uint64_t max_matches, uint64_t max_scan_bytes,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && generation == observation_value);
    assert(needle != NULL && strcmp(needle, "exact \xc3\xa9\xf0\x9f\x98\x80") == 0);
    assert(encoding >= 1 && encoding <= 3);
    assert(max_matches == 256 && max_scan_bytes == UINT64_C(4294967296));
    ++counts[FIND]; poll_context(poll, context);
    assert(strcmp(needle, "exact \xc3\xa9\xf0\x9f\x98\x80") == 0);
    return response();
}
char *fcb_observed_reader_find_page(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t encoding, uint64_t search_mode, uint64_t case_sensitive, uint64_t count_all_matches,
    uint64_t start_after, uint64_t max_matches, uint64_t max_scan_bytes,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && generation == observation_value);
    assert(search_mode <= 2 && case_sensitive <= 1 && count_all_matches <= 1);
    const char *expected = search_mode == 2 ? expression_query
        : search_mode == 1 ? "exact_\xc3\xa9" : "exact \xc3\xa9\xf0\x9f\x98\x80";
    assert(needle != NULL && strcmp(needle, expected) == 0);
    assert(encoding >= 1 && encoding <= 3 && start_after == offset_value);
    assert(max_matches == 256 && max_scan_bytes == UINT64_C(4294967296));
    ++counts[PAGED_FIND]; counts[PAGED_COUNTED] += (uint32_t)count_all_matches;
    counts[PAGED_LOWERCASE] += case_sensitive == 0; counts[PAGED_OCCURRENCES] += search_mode == 1;
    counts[PAGED_EXPRESSION] += search_mode == 2;
    encoding_bits |= 1u << (unsigned)encoding;
    poll_context(poll, context);
    assert(strcmp(needle, expected) == 0);
    return response();
}
char *fcb_observed_reader_find_bytes_page(uint64_t handle, uint64_t generation,
    const uint8_t *needle, uint64_t needle_len, uint64_t encoding,
    uint64_t count_all_matches, uint64_t start_after, uint64_t max_matches,
    uint64_t max_scan_bytes, fcb_observed_reader_poll poll, void *context) {
    static const uint8_t expected[] = { 0xef, 0xbb, 0xbf, 0x00, 0xff, 0xc3, 0x28 };
    assert(handle == handle_value && generation == observation_value);
    assert(needle != NULL && needle_len == sizeof(expected));
    assert(memcmp(needle, expected, sizeof(expected)) == 0);
    assert(encoding >= 1 && encoding <= 3 && count_all_matches <= 1);
    assert(start_after == 0 || start_after == offset_value);
    assert(max_matches == 256 && max_scan_bytes == UINT64_C(4294967296));
    ++counts[RAW_FIND]; counts[RAW_COUNTED] += (uint32_t)count_all_matches;
    counts[RAW_PAGED] += start_after != 0;
    encoding_bits |= 1u << (unsigned)encoding;
    poll_context(poll, context);
    /* Binary borrowing must survive callback execution, including bytes after NUL. */
    assert(needle_len == sizeof(expected) && memcmp(needle, expected, sizeof(expected)) == 0);
    return response();
}
char *fcb_observed_reader_find_regex_page(uint64_t handle, uint64_t generation,
    const char *pattern, uint64_t encoding, uint64_t count_all_matches, uint64_t start_after,
    uint64_t max_matches, uint64_t max_scan_bytes, uint64_t max_transitions,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && generation == observation_value);
    assert(pattern != NULL && strcmp(pattern, regex_pattern) == 0);
    assert(encoding >= 1 && encoding <= 3 && count_all_matches <= 1);
    assert(start_after == 0 || start_after == offset_value);
    assert(max_matches == 256 && max_scan_bytes == UINT64_C(4294967296));
    assert(max_transitions <= UINT64_C(1073741824));
    regex_work = max_transitions;
    ++counts[REGEX_FIND]; counts[REGEX_COUNTED] += (uint32_t)count_all_matches;
    counts[REGEX_PAGED] += start_after != 0;
    encoding_bits |= 1u << (unsigned)encoding;
    poll_context(poll, context);
    assert(strcmp(pattern, regex_pattern) == 0);
    return response();
}
char *fcb_observed_reader_find_counted(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t encoding, uint64_t max_matches, uint64_t max_scan_bytes,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && generation == observation_value);
    assert(needle != NULL && strcmp(needle, "exact \xc3\xa9\xf0\x9f\x98\x80") == 0);
    assert(encoding >= 1 && encoding <= 3);
    assert(max_matches == 256 && max_scan_bytes == UINT64_C(4294967296));
    ++counts[COUNTED_FIND]; poll_context(poll, context);
    return response();
}
char *fcb_observed_reader_search_hit(uint64_t handle, uint64_t generation, uint64_t index) {
    assert(handle == handle_value && generation == observation_value && index == 255);
    ++counts[HIT]; return response();
}
char *fcb_observed_reader_find_matching(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t encoding, uint64_t case_sensitive, uint64_t count_all_matches,
    uint64_t max_matches, uint64_t max_scan_bytes, fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && generation == observation_value);
    assert(case_sensitive == 0 && count_all_matches <= 1);
    assert(needle != NULL && strcmp(needle, "exact \xc3\xa9\xf0\x9f\x98\x80") == 0);
    assert(encoding >= 1 && encoding <= 3 && max_matches == 256 && max_scan_bytes == UINT64_C(4294967296));
    ++counts[MATCHING_FIND]; counts[MATCHING_COUNTED] += (uint32_t)count_all_matches;
    encoding_bits |= 1u << (unsigned)encoding;
    poll_context(poll, context);
    assert(strcmp(needle, "exact \xc3\xa9\xf0\x9f\x98\x80") == 0);
    return response();
}
char *fcb_observed_reader_observe_hit(uint64_t handle, uint64_t generation, uint64_t index,
    uint64_t context_bytes, uint64_t window_bytes, fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && generation == observation_value && index == 255);
    assert(context_bytes == 1024 && window_bytes == 65536);
    ++counts[OBSERVE_HIT]; poll_context(poll, context); return response();
}
char *fcb_observed_reader_search_excerpt(uint64_t handle, uint64_t generation, uint64_t index,
    fcb_observed_reader_poll poll, void *context) {
    assert(handle == handle_value && generation == observation_value && index == 255);
    ++counts[SEARCH_EXCERPT]; poll_context(poll, context); return response();
}
char *fcb_observed_reader_compare_ranges(
    uint64_t before_owner, uint64_t before_observation, uint64_t before_start, uint64_t before_end,
    uint64_t after_owner, uint64_t after_observation, uint64_t after_start, uint64_t after_end,
    uint64_t generation, uint64_t max_edit_distance, uint64_t max_work) {
    assert(before_owner == handle_value && before_observation == observation_value);
    assert(after_owner == handle_value - 1 && after_observation == observation_value + 1);
    assert(before_start == offset_value + 3 && before_end == offset_value + 17);
    assert(after_start == offset_value + 7 && after_end == offset_value + 21);
    assert(generation == observation_value + 2 && max_edit_distance == 512 && max_work == 64 * 1024 * 1024);
    ++counts[COMPARE_RANGES];
    return response();
}
uint8_t fcb_observed_reader_cancel(uint64_t handle) {
    assert(handle == handle_value); ++counts[CANCEL]; return mode == 6 ? 0 : 1;
}
uint8_t fcb_observed_reader_close(uint64_t handle) {
    assert(handle == handle_value); ++counts[CLOSE]; return mode == 6 ? 0 : 1;
}
void fcb_free_string(char *pointer) {
    assert(pointer != NULL && pointer == owned && allocations == frees + 1);
    owned = NULL; ++frees; free(pointer);
}

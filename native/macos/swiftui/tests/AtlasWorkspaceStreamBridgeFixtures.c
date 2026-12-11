/* Production Swift transport linked to a bounded injected C ABI. This fixture
 * performs no discovery, source I/O, or engine search. */
#include "../../../../crates/fcb-bridge/include/fcb_atlas_stream_search.h"
#include "../../../../crates/fcb-bridge/include/fcb_atlas_sessions.h"
#include <assert.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum { CREATE, OPEN, SEARCH, PAGE, HIT, CLEAR, CANCEL, CLOSE, POLLS,
    PROGRESS_SEARCH, PROGRESS_CALLBACKS, STOP_POLLS, STOP_SEEN, PROGRESS_CANCELED,
    SCOPED_SEARCH, SCOPED_PROGRESS, COUNTED_SEARCH, COUNTED_PROGRESS,
    MATCHING_SEARCH, MATCHING_PROGRESS, MATCHING_COUNTED,
    OCCURRENCES_SEARCH, OCCURRENCES_PROGRESS, OCCURRENCES_COUNTED,
    WINDOW_SEARCH, WINDOW_PROGRESS, WINDOW_COUNTED, WINDOW_OCCURRENCES, WINDOW_LOWERCASE,
    EXPRESSION_SEARCH, EXPRESSION_PROGRESS, EXPRESSION_CASE_SENSITIVE,
    EXPRESSION_WINDOW_SEARCH, EXPRESSION_WINDOW_PROGRESS, EXPRESSION_WINDOW_CASE_SENSITIVE,
    POLICY_OPEN, DIRECTORY_OPEN, FILE_OPEN, RAW_SEARCH, RAW_PROGRESS, RAW_COUNTED,
    REGEX_SEARCH, REGEX_PROGRESS, COUNTERS };
static uint32_t counts[COUNTERS], allocations, frees;
static int32_t mode;
static uint32_t expected_scope;
static uint64_t expected_discovery_policy;
static char *owned;
static uint8_t expected_raw[1024];
static uint64_t expected_raw_bytes;
static uint64_t expected_regex_work, expected_regex_count, expected_regex_start;
static const uint64_t owner_value = UINT64_C(0xfedcba9876543210);
static const uint64_t generation_value = UINT64_C(0x8000000100000007);
typedef int32_t (*workspace_fixture_poll)(void *context);
extern void workspace_stream_fixture_cancel(void *context);
void workspace_stream_fixture_reset(void) {
    assert(owned == NULL && allocations == frees);
    memset(counts, 0, sizeof(counts)); allocations = frees = 0; mode = 0; expected_scope = 0;
    expected_discovery_policy = 0;
}
void workspace_stream_fixture_raw_expected(const uint8_t *bytes, uint64_t length) {
    assert(bytes != NULL && length > 0 && length <= sizeof(expected_raw));
    memcpy(expected_raw, bytes, (size_t)length); expected_raw_bytes = length;
}
void workspace_stream_fixture_mode(int32_t value) { mode = value; }
void workspace_stream_fixture_scope(uint32_t value) { expected_scope = value; }
void workspace_stream_fixture_discovery_policy(uint64_t value) { expected_discovery_policy = value; }
void workspace_stream_fixture_regex_expected(uint64_t work, uint64_t counted, uint64_t start) {
    expected_regex_work = work; expected_regex_count = counted; expected_regex_start = start;
}
uint32_t workspace_stream_fixture_count(uint32_t kind) { assert(kind < COUNTERS); return counts[kind]; }
uint32_t workspace_stream_fixture_allocations(void) { return allocations; }
uint32_t workspace_stream_fixture_frees(void) { return frees; }

static void poll_context(workspace_fixture_poll poll, void *context) {
    assert(poll != NULL && context != NULL); ++counts[POLLS]; assert(poll(context) == 0);
    if (mode == 4 || mode == 5) {
        workspace_stream_fixture_cancel(context); ++counts[POLLS]; assert(poll(context) != 0);
    }
}
/* Full injected wire examples pass through the actual Swift bridge and decoder.
 * They deliberately retain a high-bit owner/generation and a Unicode literal. */
#define OWNER "\"owner\":\"18364758544493064720\",\"source_manifest\":\"1\",\"layout_revision\":\"1\""
#define ROOT "\"root_path\":{\"encoding\":\"unix-bytes\",\"hex\":\"2f7265706f2dc3a9\",\"display\":\"/repo-é\"}"
#define GENERATION "\"query_generation\":\"9223372041149743111\",\"last_attempt\":\"9223372041149743111\""
#define COMMON OWNER "," ROOT "," GENERATION "," \
    "\"scope\":\"catalogued-whole-files\",\"strategy\":\"streaming-whole-file\",\"mode\":\"exact-decoded-literal\"," \
    "\"capture_kind\":\"literal-witnesses-only\",\"source_observation\":\"per-file-streams-not-atomic-workspace\"," \
    "\"catalogued_files\":\"1\",\"discovery_policy\":\"product-defaults/no-rule-files-v1\",\"excluded_entries\":\"0\""
#define NEEDLE "\"needle\":\"exact é😀\""
#define ROW "\"index\":\"0\",\"occurrence_id\":\"1\",\"file_id\":\"1\",\"node_ordinal\":\"1\",\"source_revision\":\"1\"," \
    "\"path\":{\"encoding\":\"unix-bytes\",\"hex\":\"6c617267652e747874\",\"display\":\"large.txt\"}," \
    "\"original_range\":{\"start\":\"32\",\"end\":\"44\"},\"encoding\":\"utf8\",\"observed_length\":\"64\",\"final_observed_length\":\"64\"," \
    "\"consistency\":\"unchanged-metadata-not-atomic\",\"file_state\":\"complete-observed-input\",\"file_complete\":true,\"file_error_code\":null," \
    "\"witness_sha256\":\"1dd22bef0082e070caf6cfda614fc6c4d589c241ab0bbc380025fb7117a31a84\""
static const char *success(unsigned kind) {
    if (kind == OPEN) {
        return "{\"schema\":\"fcb.atlas-session/1\",\"status\":\"ok\",\"command\":\"info\"," OWNER "," ROOT ","
            "\"catalogued_files\":\"1\",\"workspace_files\":\"1\",\"discovery_complete\":true,\"scope\":\"all\","
            "\"retention\":\"frozen-catalog-and-spatial-index\"}";
    }
    if (kind == SEARCH) {
        return "{\"schema\":\"fcb.atlas-stream-search/1\",\"status\":\"ok\",\"command\":\"search\"," COMMON "," NEEDLE ","
            "\"discovery_complete\":true,\"search_complete\":true,\"truncated\":false,\"stop_reason\":null,"
            "\"files_examined\":\"1\",\"files_unexamined\":\"0\",\"incomplete_files\":\"0\",\"unavailable_files\":\"0\","
            "\"unsupported_files\":\"0\",\"failed_files\":\"0\",\"matching_files\":\"1\",\"retained_hits\":\"1\",\"matches_seen\":\"1\","
            "\"payload_bytes_read\":\"64\",\"scanned_input_bytes\":\"64\",\"read_calls\":\"1\",\"interrupted_read_calls\":\"0\","
            "\"peak_input_buffer_bytes\":\"64\",\"retained_witness_bytes\":\"12\","
            "\"limits\":{\"max_matches\":\"256\",\"max_scan_bytes\":\"4294967296\",\"max_read_calls\":\"1048576\"},"
            "\"page_offset\":\"0\",\"page_count\":\"1\",\"hits\":[{" ROW "}],\"next_offset\":null,"
            "\"diagnostics\":[],\"diagnostics_truncated\":false}";
    }
    assert(kind == HIT);
    return "{\"schema\":\"fcb.atlas-stream-search/1\",\"status\":\"ok\",\"command\":\"hit\"," COMMON "," NEEDLE ","
        "\"hit\":{" ROW ",\"text\":\"exact é😀\",\"original_hex\":\"657861637420c3a9f09f9880\"},"
        "\"additional_source_bytes_read\":\"0\",\"additional_read_calls\":\"0\"}";
}
static char *response(unsigned kind) {
    assert(owned == NULL);
    if (mode == 1 || mode == 5) return NULL;
    if (mode == 2) {
        owned = malloc(2); assert(owned != NULL); owned[0] = (char)255; owned[1] = 0;
    } else if (mode == 3) {
        size_t length = 8 * 1024 * 1024 + 1;
        owned = malloc(length + 1); assert(owned != NULL); memset(owned, 'x', length); owned[length] = 0;
    } else if (mode == 7) {
        const char *value = success(kind); size_t length = strlen(value) + 1;
        owned = malloc(length); assert(owned != NULL); memcpy(owned, value, length);
    } else {
        const char value[] = "{\"fixture\":\"workspace-stream\"}";
        owned = malloc(sizeof(value)); assert(owned != NULL); memcpy(owned, value, sizeof(value));
    }
    ++allocations; return owned;
}
uint64_t fcb_atlas_create(void) { ++counts[CREATE]; return mode == 6 ? 0 : owner_value; }
char *fcb_atlas_open_cancelable(uint64_t owner, const char *root, uint64_t maximum_files,
    workspace_fixture_poll poll, void *context) {
    assert(owner == owner_value && maximum_files == 20000 && root != NULL);
    assert(strcmp(root, "/repo-\xc3\xa9") == 0); ++counts[OPEN]; poll_context(poll, context);
    assert(strcmp(root, "/repo-\xc3\xa9") == 0); return response(OPEN);
}

static char *scoped_open(unsigned kind, uint64_t owner, const char *root,
    const uint8_t *path, uint64_t path_len, uint64_t maximum_files, uint64_t policy,
    workspace_fixture_poll poll, void *context) {
    static const uint8_t directory[] = {0x73, 0x72, 0x63, 0x2f, 0xff, 0x5c};
    static const uint8_t file[] = {0x73, 0x72, 0x63, 0x2f, 0xff, 0x5c, 0x2f, 0x6c, 0x61, 0x74, 0x65, 0x2e, 0x72, 0x73};
    assert(owner == owner_value && root != NULL && strcmp(root, "/repo-\xc3\xa9") == 0);
    assert(policy == expected_discovery_policy && policy <= 1);
    if (kind == POLICY_OPEN) {
        assert(path == NULL && path_len == 0 && maximum_files == 20000);
    } else {
        const uint8_t *expected = kind == FILE_OPEN ? file : directory;
        const size_t length = kind == FILE_OPEN ? sizeof(file) : sizeof(directory);
        assert(path != NULL && path_len == length && memcmp(path, expected, length) == 0);
        assert(maximum_files == (kind == FILE_OPEN ? 1 : 20000));
    }
    ++counts[OPEN]; ++counts[kind]; poll_context(poll, context);
    if (kind == FILE_OPEN) { assert(path_len == sizeof(file) && memcmp(path, file, sizeof(file)) == 0); }
    if (kind == DIRECTORY_OPEN) { assert(path_len == sizeof(directory) && memcmp(path, directory, sizeof(directory)) == 0); }
    return response(OPEN);
}
char *fcb_atlas_open_with_policy_cancelable(uint64_t owner, const char *root,
    uint64_t maximum_files, uint64_t policy, workspace_fixture_poll poll, void *context) {
    return scoped_open(POLICY_OPEN, owner, root, NULL, 0, maximum_files, policy, poll, context);
}
char *fcb_atlas_open_directory_with_policy_cancelable(uint64_t owner, const char *root,
    const uint8_t *path, uint64_t path_len, uint64_t maximum_files, uint64_t policy,
    workspace_fixture_poll poll, void *context) {
    return scoped_open(DIRECTORY_OPEN, owner, root, path, path_len, maximum_files, policy, poll, context);
}
char *fcb_atlas_open_file_with_policy_cancelable(uint64_t owner, const char *root,
    const uint8_t *path, uint64_t path_len, uint64_t maximum_files, uint64_t policy,
    workspace_fixture_poll poll, void *context) {
    return scoped_open(FILE_OPEN, owner, root, path, path_len, maximum_files, policy, poll, context);
}
static char *fixture_search(uint64_t owner, const char *needle, uint64_t maximum_matches,
    uint64_t maximum_bytes, uint64_t maximum_calls, workspace_fixture_poll poll, void *context,
    const char *expected_needle) {
    assert(owner == owner_value && needle != NULL && maximum_matches == 256);
    assert(maximum_bytes == UINT64_C(4294967296) && maximum_calls == 1048576);
    assert(strcmp(needle, expected_needle) == 0);
    ++counts[SEARCH]; poll_context(poll, context);
    assert(strcmp(needle, expected_needle) == 0); return response(SEARCH);
}
static char *fixture_progress(uint64_t owner, const char *needle, uint64_t maximum_matches,
    uint64_t maximum_bytes, uint64_t maximum_calls, workspace_fixture_poll poll,
    workspace_fixture_poll stop, fcb_atlas_stream_progress_callback progress, void *context,
    const char *expected_needle) {
    assert(owner == owner_value && needle != NULL && maximum_matches == 256);
    assert(maximum_bytes == UINT64_C(4294967296) && maximum_calls == 1048576);
    assert(strcmp(needle, expected_needle) == 0);
    assert(poll != NULL && stop != NULL && progress != NULL && context != NULL);
    ++counts[PROGRESS_SEARCH]; ++counts[POLLS]; assert(poll(context) == 0);
    ++counts[STOP_POLLS];
    if (stop(context) != 0) { ++counts[STOP_SEEN]; return response(SEARCH); }
    uint8_t borrowed[] = "{\"fixture\":\"workspace-progress\"}";
    const uint8_t invalid[] = { 255 };
    ++counts[PROGRESS_CALLBACKS];
    if (mode == 8) progress(invalid, sizeof(invalid), context);
    else if (mode == 9) progress(borrowed, UINT64_C(8) * 1024 * 1024 + 1, context);
    else if (mode == 10) progress(NULL, 1, context);
    else if (mode == 11) progress(borrowed, 0, context);
    else progress(borrowed, sizeof(borrowed) - 1, context);
    // A retained callback pointer would now see changed bytes. Swift must have
    // copied exactly the supplied range before the synchronous callback returned.
    memset(borrowed, 'x', sizeof(borrowed));
    ++counts[POLLS];
    if (poll(context) != 0) { ++counts[PROGRESS_CANCELED]; return response(SEARCH); }
    ++counts[STOP_POLLS];
    if (stop(context) != 0) ++counts[STOP_SEEN];
    assert(strcmp(needle, expected_needle) == 0);
    return response(SEARCH);
}

char *fcb_atlas_stream_search_cancelable(uint64_t owner, const char *needle, uint64_t maximum_matches,
    uint64_t maximum_bytes, uint64_t maximum_calls, workspace_fixture_poll poll, void *context) {
    return fixture_search(owner, needle, maximum_matches, maximum_bytes, maximum_calls, poll, context,
        "exact \xc3\xa9\xf0\x9f\x98\x80");
}
char *fcb_atlas_stream_search_progress(uint64_t owner, const char *needle, uint64_t maximum_matches,
    uint64_t maximum_bytes, uint64_t maximum_calls, workspace_fixture_poll poll,
    workspace_fixture_poll stop, fcb_atlas_stream_progress_callback progress, void *context) {
    return fixture_progress(owner, needle, maximum_matches, maximum_bytes, maximum_calls, poll,
        stop, progress, context, "exact \xc3\xa9\xf0\x9f\x98\x80");
}

static void check_scope(const char *extensions, const char *filenames, uint64_t path_kind, const char *path) {
    switch (expected_scope) {
    case 0:
        assert(extensions == NULL && filenames == NULL && path_kind == 0 && path == NULL);
        break;
    case 1:
        assert(extensions != NULL && strcmp(extensions, "rs,swift") == 0);
        assert(filenames != NULL && strcmp(filenames, "cargo.toml") == 0);
        assert(path_kind == 1 && path != NULL && strcmp(path, "src/\xc3\xa9") == 0);
        break;
    case 2:
        assert(extensions == NULL && filenames == NULL);
        assert(path_kind == 2 && path != NULL && strcmp(path, "src/main.rs") == 0);
        break;
    case 3:
        assert(extensions != NULL && extensions[0] == 0 && filenames != NULL && filenames[0] == 0);
        assert(path_kind == 0 && path == NULL);
        break;
    case 4:
        assert(extensions == NULL && filenames == NULL);
        assert(path_kind == 3 && path != NULL && strcmp(path, "7372632fff2e7273") == 0);
        break;
    default: assert(0 && "Unexpected scoped request");
    }
}
char *fcb_atlas_stream_search_scoped_cancelable(uint64_t owner, const char *needle,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    workspace_fixture_poll poll, void *context) {
    ++counts[SCOPED_SEARCH]; check_scope(extensions, filenames, path_kind, path);
    char *result = fcb_atlas_stream_search_cancelable(owner, needle, maximum_matches,
        maximum_bytes, maximum_calls, poll, context);
    check_scope(extensions, filenames, path_kind, path);
    return result;
}
char *fcb_atlas_stream_search_scoped_progress(uint64_t owner, const char *needle,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    ++counts[SCOPED_PROGRESS]; check_scope(extensions, filenames, path_kind, path);
    char *result = fcb_atlas_stream_search_progress(owner, needle, maximum_matches,
        maximum_bytes, maximum_calls, poll, stop, progress, context);
    check_scope(extensions, filenames, path_kind, path);
    return result;
}
char *fcb_atlas_stream_search_scoped_counted_progress(uint64_t owner, const char *needle,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    check_scope(extensions, filenames, path_kind, path);
    char *result;
    if (stop == NULL && progress == NULL) {
        ++counts[COUNTED_SEARCH];
        result = fcb_atlas_stream_search_cancelable(owner, needle, maximum_matches,
            maximum_bytes, maximum_calls, poll, context);
    } else {
        assert(stop != NULL && progress != NULL);
        ++counts[COUNTED_PROGRESS];
        result = fcb_atlas_stream_search_progress(owner, needle, maximum_matches,
            maximum_bytes, maximum_calls, poll, stop, progress, context);
    }
    check_scope(extensions, filenames, path_kind, path);
    return result;
}

char *fcb_atlas_stream_search_page(uint64_t owner, uint64_t generation, uint64_t start, uint64_t count) {
    assert(owner == owner_value && generation == generation_value && start == 224 && count == 32);
    ++counts[PAGE]; return response(PAGE);
}
char *fcb_atlas_stream_search_scoped_matching_progress(uint64_t owner, const char *needle,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t count_all_matches,
    workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    assert(case_sensitive == 0 && count_all_matches <= 1);
    counts[MATCHING_COUNTED] += (uint32_t)count_all_matches;
    check_scope(extensions, filenames, path_kind, path);
    char *result;
    if (stop == NULL && progress == NULL) {
        ++counts[MATCHING_SEARCH];
        result = fcb_atlas_stream_search_cancelable(owner, needle, maximum_matches,
            maximum_bytes, maximum_calls, poll, context);
    } else {
        assert(stop != NULL && progress != NULL);
        ++counts[MATCHING_PROGRESS];
        result = fcb_atlas_stream_search_progress(owner, needle, maximum_matches,
            maximum_bytes, maximum_calls, poll, stop, progress, context);
    }
    check_scope(extensions, filenames, path_kind, path);
    return result;
}
char *fcb_atlas_stream_search_scoped_occurrences_progress(uint64_t owner, const char *needle,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t count_all_matches, workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    assert(count_all_matches <= 1);
    counts[OCCURRENCES_COUNTED] += (uint32_t)count_all_matches;
    check_scope(extensions, filenames, path_kind, path);
    const char *identifier = "token_\xc3\xa9\xf0\x9f\x98\x80";
    char *result;
    if (stop == NULL && progress == NULL) {
        ++counts[OCCURRENCES_SEARCH];
        result = fixture_search(owner, needle, maximum_matches, maximum_bytes, maximum_calls,
            poll, context, identifier);
    } else {
        assert(stop != NULL && progress != NULL);
        ++counts[OCCURRENCES_PROGRESS];
        result = fixture_progress(owner, needle, maximum_matches, maximum_bytes, maximum_calls,
            poll, stop, progress, context, identifier);
    }
    check_scope(extensions, filenames, path_kind, path);
    return result;
}
char *fcb_atlas_stream_search_scoped_page_progress(uint64_t owner, const char *needle,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t count_all_matches, uint64_t occurrences, uint64_t start_after,
    workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    assert(case_sensitive <= 1 && count_all_matches <= 1 && occurrences <= 1);
    assert(start_after == UINT64_C(9007199254740993)
        || (start_after == 0 && occurrences == 1 && case_sensitive == 0)); /* first/later lowercase identifiers */
    counts[WINDOW_COUNTED] += (uint32_t)count_all_matches;
    counts[WINDOW_OCCURRENCES] += (uint32_t)occurrences;
    counts[WINDOW_LOWERCASE] += (uint32_t)(case_sensitive == 0);
    check_scope(extensions, filenames, path_kind, path);
    const char *expected = occurrences ? "token_\xc3\xa9\xf0\x9f\x98\x80" : "exact \xc3\xa9\xf0\x9f\x98\x80";
    char *result;
    if (stop == NULL && progress == NULL) {
        ++counts[WINDOW_SEARCH];
        result = fixture_search(owner, needle, maximum_matches, maximum_bytes, maximum_calls, poll, context, expected);
    } else {
        assert(stop != NULL && progress != NULL);
        ++counts[WINDOW_PROGRESS];
        result = fixture_progress(owner, needle, maximum_matches, maximum_bytes, maximum_calls,
            poll, stop, progress, context, expected);
    }
    check_scope(extensions, filenames, path_kind, path);
    return result;
}
char *fcb_atlas_stream_search_scoped_expression_progress(uint64_t owner, const char *query,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    assert(case_sensitive <= 1);
    counts[EXPRESSION_CASE_SENSITIVE] += (uint32_t)case_sensitive;
    check_scope(extensions, filenames, path_kind, path);
    const char *expression = "\"exact \xc3\xa9\xf0\x9f\x98\x80\" required -forbidden path:src/ lang:rust";
    char *result;
    if (stop == NULL && progress == NULL) {
        ++counts[EXPRESSION_SEARCH];
        result = fixture_search(owner, query, maximum_matches, maximum_bytes, maximum_calls,
            poll, context, expression);
    } else {
        assert(stop != NULL && progress != NULL);
        ++counts[EXPRESSION_PROGRESS];
        result = fixture_progress(owner, query, maximum_matches, maximum_bytes, maximum_calls,
            poll, stop, progress, context, expression);
    }
    check_scope(extensions, filenames, path_kind, path);
    return result;
}
char *fcb_atlas_stream_search_scoped_expression_page_progress(uint64_t owner, const char *query,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t start_after,
    workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    assert(case_sensitive <= 1 && start_after == UINT64_C(9007199254740993));
    counts[EXPRESSION_WINDOW_CASE_SENSITIVE] += (uint32_t)case_sensitive;
    check_scope(extensions, filenames, path_kind, path);
    const char *expression = "\"exact \xc3\xa9\xf0\x9f\x98\x80\" required -forbidden path:src/ lang:rust";
    char *result;
    if (stop == NULL && progress == NULL) {
        ++counts[EXPRESSION_WINDOW_SEARCH];
        result = fixture_search(owner, query, maximum_matches, maximum_bytes, maximum_calls,
            poll, context, expression);
    } else {
        assert(stop != NULL && progress != NULL);
        ++counts[EXPRESSION_WINDOW_PROGRESS];
        result = fixture_progress(owner, query, maximum_matches, maximum_bytes, maximum_calls,
            poll, stop, progress, context, expression);
    }
    check_scope(extensions, filenames, path_kind, path);
    return result;
}
char *fcb_atlas_stream_search_hit(uint64_t owner, uint64_t generation, uint64_t index) {
    assert(owner == owner_value && generation == generation_value && index == (mode == 7 ? 0 : 255));
    ++counts[HIT]; return response(HIT);
}
char *fcb_atlas_stream_search_clear(uint64_t owner) {
    assert(owner == owner_value); ++counts[CLEAR]; return response(CLEAR);
}
uint8_t fcb_atlas_cancel(uint64_t owner) { assert(owner == owner_value); ++counts[CANCEL]; return mode == 6 ? 0 : 1; }
uint8_t fcb_atlas_close(uint64_t owner) { assert(owner == owner_value); ++counts[CLOSE]; return mode == 6 ? 0 : 1; }
void fcb_free_string(char *pointer) {
    assert(pointer != NULL && pointer == owned && allocations == frees + 1);
    owned = NULL; ++frees; free(pointer);
}

/* Binary query framing is checked independently from callback/owned-response
 * helpers. In particular, no strlen/C-string conversion sees these bytes. */
char *fcb_atlas_stream_search_scoped_raw_page_progress(uint64_t owner, const uint8_t *needle,
    uint64_t needle_bytes, uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t count_all_matches, uint64_t start_after,
    workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    assert(needle != NULL && needle_bytes == expected_raw_bytes && needle_bytes > 0 && needle_bytes <= 1024);
    assert(memcmp(needle, expected_raw, (size_t)needle_bytes) == 0);
    assert(count_all_matches <= 1 && (start_after == 0 || start_after == UINT64_C(9007199254740993)));
    counts[RAW_COUNTED] += (uint32_t)count_all_matches;
    check_scope(extensions, filenames, path_kind, path);
    char *result;
    if (stop == NULL && progress == NULL) {
        ++counts[RAW_SEARCH];
        result = fixture_search(owner, "raw", maximum_matches, maximum_bytes, maximum_calls, poll, context, "raw");
    } else {
        assert(stop != NULL && progress != NULL); ++counts[RAW_PROGRESS];
        result = fixture_progress(owner, "raw", maximum_matches, maximum_bytes, maximum_calls,
            poll, stop, progress, context, "raw");
    }
    assert(memcmp(needle, expected_raw, (size_t)needle_bytes) == 0);
    check_scope(extensions, filenames, path_kind, path);
    return result;
}

char *fcb_atlas_stream_search_scoped_regex_page_progress(uint64_t owner, const char *pattern,
    uint64_t maximum_matches, uint64_t maximum_bytes, uint64_t maximum_calls, uint64_t maximum_work,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t count_all_matches, uint64_t start_after,
    workspace_fixture_poll poll, workspace_fixture_poll stop,
    fcb_atlas_stream_progress_callback progress, void *context) {
    assert(maximum_work == expected_regex_work && maximum_work <= UINT64_C(1073741824));
    assert(count_all_matches == expected_regex_count && start_after == expected_regex_start);
    const char *expected = "(?:exact \xc3\xa9\xf0\x9f\x98\x80|ERROR[^\\n]{0,120})";
    check_scope(extensions, filenames, path_kind, path);
    char *result;
    if (stop == NULL && progress == NULL) {
        ++counts[REGEX_SEARCH];
        result = fixture_search(owner, pattern, maximum_matches, maximum_bytes, maximum_calls,
            poll, context, expected);
    } else {
        assert(stop != NULL && progress != NULL); ++counts[REGEX_PROGRESS];
        result = fixture_progress(owner, pattern, maximum_matches, maximum_bytes, maximum_calls,
            poll, stop, progress, context, expected);
    }
    check_scope(extensions, filenames, path_kind, path);
    return result;
}

// Fixed C-boundary fixture, not a substitute Rust engine. Sequential tests only.
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <assert.h>
#include <stdatomic.h>

static char *responses[5][24]; // open, begin, step, page, captured reader import
static unsigned cursors[5];
static _Atomic unsigned counts[21]; // create/open/begin/step/page/close/alloc/free/import/scoped-begin/path-begin/structure-begin/matching-begin/expression-begin/counted-begin/counted-expression/directory-open/file-open/matching-structure-begin/live-window-begin/regex-begin
static int cancel_step, refuse_create;
static uint64_t active_generation = 1;
static uint64_t expected_window_generation, expected_window_source, expected_window_accepted, expected_window_offset;
static uint64_t expected_import_generation, expected_import_hit = 1;
static char expected_extensions[1025], expected_filenames[1025];
static int expected_all;
static uint64_t expected_path_kind;
static char expected_path[4097];
static uint64_t expected_mode, expected_name_mode;
static char expected_expression[1025];
static char expected_regex[1025];
static uint64_t expected_matches = 1000;
static uint64_t expected_expression_case, expected_counted_case, expected_policy;
static uint8_t expected_directory[2048], expected_file[2048];
static uint64_t expected_directory_length, expected_file_length;
extern void fixture_mark_canceled(void *);

void fixture_reset(void) {
    for (unsigned i = 0; i < 5; ++i) {
        for (unsigned j = 0; j < 24; ++j) { free(responses[i][j]); responses[i][j] = NULL; }
        cursors[i] = 0;
    }
    for (unsigned i = 0; i < 21; ++i) atomic_store(&counts[i], 0);
    expected_extensions[0] = expected_filenames[0] = 0;
    expected_all = 1; expected_path_kind = 0; expected_path[0] = 0; expected_directory_length = expected_file_length = 0;
    cancel_step = refuse_create = 0;
    active_generation = 1;
    expected_window_generation = expected_window_source = expected_window_accepted = expected_window_offset = 0;
    expected_import_generation = 0; expected_import_hit = 1;
    expected_mode = expected_name_mode = 0;
    expected_expression[0] = 0; expected_expression_case = expected_counted_case = 1; expected_policy = 0;
    expected_regex[0] = 0; expected_matches = 1000;
}
void fixture_set(unsigned kind, unsigned index, const char *text) {
    assert(kind < 5 && index < 24);
    free(responses[kind][index]); responses[kind][index] = strdup(text);
}
unsigned fixture_count(unsigned key) { assert(key < 21); return atomic_load(&counts[key]); }
void fixture_expect_regex(const char *pattern) {
    assert(pattern && strlen(pattern) > 0 && strlen(pattern) <= 1024);
    strcpy(expected_regex, pattern); expected_matches = 64;
}
void fixture_expect_policy(uint64_t policy) { assert(policy <= 1); expected_policy = policy; }
void fixture_expect_directory(const uint8_t *directory, uint64_t length) {
    assert(directory && length > 0 && length <= sizeof(expected_directory));
    memcpy(expected_directory, directory, (size_t)length); expected_directory_length = length;
}
void fixture_expect_file(const uint8_t *file, uint64_t length) {
    assert(file && length > 0 && length <= sizeof(expected_file));
    memcpy(expected_file, file, (size_t)length); expected_file_length = length;
}
void fixture_expect_scope(const char *extensions, const char *filenames) {
    if (!extensions || !filenames) {
        assert(!extensions && !filenames); expected_all = 1; return;
    }
    assert(extensions && filenames && strlen(extensions) <= 1024 && strlen(filenames) <= 1024);
    expected_all = 0;
    strcpy(expected_extensions, extensions); strcpy(expected_filenames, filenames);
}
void fixture_expect_path(uint64_t kind, const char *path) {
    assert(kind >= 1 && kind <= 3 && path && strlen(path) <= 4096);
    expected_path_kind = kind; strcpy(expected_path, path);
}
void fixture_expect_structure(uint64_t mode, uint64_t name_mode) {
    assert(((mode == 1 || mode == 2) && name_mode <= 2) || (mode == 4 && name_mode == 0));
    expected_mode = mode; expected_name_mode = name_mode;
}
void fixture_expect_expression(const char *expression, uint64_t case_sensitive) {
    assert(expression && strlen(expression) <= 1024 && case_sensitive <= 1);
    strcpy(expected_expression, expression); expected_expression_case = case_sensitive;
}
void fixture_expect_counted_case(uint64_t case_sensitive) {
    assert(case_sensitive <= 1); expected_counted_case = case_sensitive;
}
static void check_scope(const char *extensions, const char *filenames) {
    if (expected_all) { assert(!extensions && !filenames); }
    else { assert(extensions && filenames && !strcmp(extensions, expected_extensions) && !strcmp(filenames, expected_filenames)); }
}
void fixture_cancel_step(void) { cancel_step = 1; }
void fixture_resume_step(void) { cancel_step = 0; }
void fixture_expect_live_window(uint64_t generation, uint64_t source_generation,
                                uint64_t accepted_generation, uint64_t offset) {
    assert(generation > 1 && source_generation > 0 && accepted_generation > 0
        && generation > source_generation && generation > accepted_generation);
    expected_window_generation = generation; expected_window_source = source_generation;
    expected_window_accepted = accepted_generation; expected_window_offset = offset;
}
void fixture_expect_import(uint64_t generation, uint64_t hit) {
    assert(generation > 0 && hit > 0);
    expected_import_generation = generation; expected_import_hit = hit;
}
void fixture_refuse_create(void) { refuse_create = 1; }
static char *next(unsigned kind) {
    unsigned index = cursors[kind]++;
    assert(index < 24);
    if (!responses[kind][index]) return NULL;
    ++counts[6]; return strdup(responses[kind][index]);
}
uint64_t fcb_atlas_create(void) { ++counts[0]; return refuse_create ? 0 : 11; }
char *fcb_atlas_open_with_policy_cancelable(uint64_t handle, const char *root, uint64_t files,
                              uint64_t policy, int32_t (*poll)(void *), void *context) {
    assert(policy == expected_policy && expected_directory_length == 0 && expected_file_length == 0);
    assert(handle == 11 && strcmp(root, "/project") == 0 && files == (expected_path_kind == 3 ? 20000 : 4096));
    assert(poll && context); ++counts[1];
    if (poll(context)) return NULL;
    return next(0);
}
char *fcb_atlas_open_directory_with_policy_cancelable(uint64_t handle, const char *root,
                              const uint8_t *directory, uint64_t directory_length, uint64_t files,
                              uint64_t policy, int32_t (*poll)(void *), void *context) {
    assert(policy == expected_policy && expected_file_length == 0 && directory && directory_length > 0
        && directory_length == expected_directory_length
        && !memcmp(directory, expected_directory, (size_t)directory_length));
    assert(handle == 11 && !strcmp(root, "/project") && files == (expected_path_kind == 3 ? 20000 : 4096));
    assert(poll && context); ++counts[1]; ++counts[16];
    if (poll(context)) return NULL;
    return next(0);
}
char *fcb_atlas_open_file_with_policy_cancelable(uint64_t handle, const char *root,
                              const uint8_t *file, uint64_t file_length, uint64_t files,
                              uint64_t policy, int32_t (*poll)(void *), void *context) {
    assert(policy == expected_policy && expected_directory_length == 0 && file && file_length > 0
        && file_length == expected_file_length && !memcmp(file, expected_file, (size_t)file_length));
    assert(handle == 11 && !strcmp(root, "/project") && files == 1);
    assert(poll && context); ++counts[1]; ++counts[17];
    if (poll(context)) return NULL;
    return next(0);
}
char *fcb_atlas_search_begin(uint64_t handle, uint64_t generation, const char *query,
                           uint64_t matches, uint64_t files, uint64_t file_bytes, uint64_t source_bytes) {
    assert(handle == 11 && generation == 1 && query && strlen(query));
    assert(matches == 1000 && files == 4096 && file_bytes == 1024 * 1024 && source_bytes == 32 * 1024 * 1024);
    ++counts[2]; return next(1);
}
char *fcb_atlas_search_begin_scoped(uint64_t handle, uint64_t generation, const char *query,
                                  const char *extensions, const char *filenames,
                                  uint64_t matches, uint64_t files, uint64_t file_bytes, uint64_t source_bytes) {
    check_scope(extensions, filenames);
    ++counts[9];
    return fcb_atlas_search_begin(handle, generation, query, matches, files, file_bytes, source_bytes);
}
char *fcb_atlas_search_begin_path_scoped(uint64_t handle, uint64_t generation, const char *query,
                                       const char *extensions, const char *filenames,
                                       uint64_t path_kind, const char *path,
                                       uint64_t matches, uint64_t files, uint64_t file_bytes, uint64_t source_bytes) {
    check_scope(extensions, filenames);
    assert(path_kind == expected_path_kind && path && !strcmp(path, expected_path));
    ++counts[10];
    return fcb_atlas_search_begin(handle, generation, query, matches, files, file_bytes, source_bytes);
}
char *fcb_atlas_structure_begin(uint64_t handle, uint64_t generation, uint64_t mode, uint64_t name_mode,
                                const char *query, const char *extensions, const char *filenames,
                                uint64_t path_kind, const char *path,
                                uint64_t matches, uint64_t files, uint64_t file_bytes, uint64_t source_bytes) {
    assert(mode == expected_mode && name_mode == expected_name_mode);
    check_scope(extensions, filenames);
    assert(path_kind == expected_path_kind);
    if (path_kind == 0) { assert(!path); }
    else { assert(path && !strcmp(path, expected_path)); }
    ++counts[11];
    return fcb_atlas_search_begin(handle, generation, query, matches, files, file_bytes, source_bytes);
}
char *fcb_atlas_structure_begin_matching(uint64_t handle, uint64_t generation, uint64_t mode, uint64_t name_mode,
                                        const char *query, const char *extensions, const char *filenames,
                                        uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                        uint64_t matches, uint64_t files, uint64_t file_bytes, uint64_t source_bytes) {
    assert((mode == 1 || mode == 2 || mode == 4) && case_sensitive == 0);
    assert(mode != 4 || name_mode == 0);
    ++counts[18];
    return fcb_atlas_structure_begin(handle, generation, mode, name_mode, query, extensions, filenames,
        path_kind, path, matches, files, file_bytes, source_bytes);
}
char *fcb_atlas_search_begin_counted_matching(uint64_t handle, uint64_t generation, const char *query,
                                     const char *extensions, const char *filenames,
                                     uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                     uint64_t matches, uint64_t files, uint64_t file_bytes, uint64_t source_bytes) {
    assert(case_sensitive == expected_counted_case); ++counts[14];
    if (path_kind != 0) {
        return fcb_atlas_search_begin_path_scoped(handle, generation, query, extensions, filenames,
            path_kind, path, matches, files, file_bytes, source_bytes);
    }
    if (!expected_all) {
        return fcb_atlas_search_begin_scoped(handle, generation, query, extensions, filenames,
            matches, files, file_bytes, source_bytes);
    }
    return fcb_atlas_search_begin(handle, generation, query, matches, files, file_bytes, source_bytes);
}
char *fcb_atlas_search_begin_matching(uint64_t handle, uint64_t generation, const char *query,
                                     const char *extensions, const char *filenames,
                                     uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                     uint64_t matches, uint64_t files, uint64_t file_bytes, uint64_t source_bytes) {
    assert(case_sensitive == 0 && path_kind == expected_path_kind);
    check_scope(extensions, filenames);
    if (path_kind == 0) { assert(!path); }
    else { assert(path && !strcmp(path, expected_path)); }
    ++counts[12];
    return fcb_atlas_search_begin(handle, generation, query, matches, files, file_bytes, source_bytes);
}
char *fcb_atlas_search_begin_expression(uint64_t handle, uint64_t generation, const char *expression,
                                      const char *extensions, const char *filenames,
                                      uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                      uint64_t matches, uint64_t files, uint64_t file_bytes,
                                      uint64_t source_bytes, uint64_t scan_bytes) {
    assert(expression && !strcmp(expression, expected_expression) && case_sensitive == expected_expression_case);
    assert(scan_bytes == 256 * 1024 * 1024 && path_kind == expected_path_kind);
    check_scope(extensions, filenames);
    if (path_kind == 0) { assert(!path); }
    else { assert(path && !strcmp(path, expected_path)); }
    ++counts[13];
    return fcb_atlas_search_begin(handle, generation, expression, matches, files, file_bytes, source_bytes);
}
char *fcb_atlas_search_begin_counted_expression(uint64_t handle, uint64_t generation, const char *expression,
                                              const char *extensions, const char *filenames,
                                              uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                              uint64_t matches, uint64_t files, uint64_t file_bytes,
                                              uint64_t source_bytes, uint64_t scan_bytes) {
    ++counts[15];
    return fcb_atlas_search_begin_expression(handle, generation, expression, extensions, filenames,
        path_kind, path, case_sensitive, matches, files, file_bytes, source_bytes, scan_bytes);
}
char *fcb_atlas_search_begin_regex(uint64_t handle, uint64_t generation, const char *pattern,
                                 const char *extensions, const char *filenames,
                                 uint64_t path_kind, const char *path, uint64_t matches, uint64_t files,
                                 uint64_t file_bytes, uint64_t source_bytes, uint64_t transitions, uint64_t flags) {
    assert(handle == 11 && generation == 1 && pattern && !strcmp(pattern, expected_regex));
    assert(matches == 64 && files == 4096 && file_bytes == 32 * 1024 * 1024
        && source_bytes == 32 * 1024 * 1024 && transitions == 1073741824 && flags == 0);
    check_scope(extensions, filenames);
    assert(path_kind == expected_path_kind);
    if (path_kind == 0) { assert(!path); }
    else { assert(path && !strcmp(path, expected_path)); }
    ++counts[2]; ++counts[20]; return next(1);
}
char *fcb_atlas_search_begin_live_window(uint64_t handle, uint64_t generation,
                                       uint64_t source_generation, uint64_t accepted_generation,
                                       uint64_t offset, uint64_t matches) {
    assert(handle == 11 && generation == expected_window_generation
        && source_generation == expected_window_source && accepted_generation == expected_window_accepted
        && offset == expected_window_offset
        && matches == expected_matches);
    active_generation = generation;
    ++counts[19]; return next(1);
}
char *fcb_atlas_search_step_cancelable(uint64_t handle, uint64_t generation,
                                     int32_t (*poll)(void *), void *context) {
    assert(handle == 11 && generation == active_generation && poll && context); ++counts[3];
    if (cancel_step) fixture_mark_canceled(context);
    // Return an allocated response even on cancellation to test the release race.
    int canceled = poll(context); assert(canceled == (cancel_step != 0));
    return next(2);
}
char *fcb_atlas_search_page(uint64_t handle, uint64_t generation, uint64_t start, uint64_t limit) {
    assert(handle == 11 && generation == active_generation && start >= (expected_regex[0] ? 1 : 64)
        && start <= expected_matches && limit == 128);
    ++counts[4]; return next(3);
}
char *fcb_atlas_search_open_reader(uint64_t handle, uint64_t reader, uint64_t generation, uint64_t hit) {
    assert(handle == 11 && reader == 100
        && generation == (expected_import_generation ? expected_import_generation : active_generation)
        && hit == expected_import_hit);
    assert(counts[5] == 0); ++counts[8]; return next(4);
}
uint8_t fcb_atlas_close(uint64_t handle) { assert(handle == 11); ++counts[5]; return 1; }
void fcb_free_string(char *text) { if (text) { ++counts[7]; free(text); } }

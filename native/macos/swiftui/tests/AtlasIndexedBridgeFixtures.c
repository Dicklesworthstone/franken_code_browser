/* ABI-shape/allocation fixtures only. These symbols do NOT implement Rust. */
#include <assert.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
static const uint64_t handle = UINT64_C(18446744073709551500);
static unsigned calls, allocated, freed;
static int mode;
static uint64_t policy = UINT64_MAX;
static uint64_t directory_length, file_length;
extern void indexed_fixture_cancel(void *);
void indexed_fixture_reset(void) { calls = allocated = freed = 0; mode = 0; policy = UINT64_MAX; directory_length = file_length = 0; }
uint64_t indexed_fixture_policy(void) { return policy; }
uint64_t indexed_fixture_directory_length(void) { return directory_length; }
uint64_t indexed_fixture_file_length(void) { return file_length; }
void indexed_fixture_mode(int next) { mode = next; }
unsigned indexed_fixture_calls(void) { return calls; }
unsigned indexed_fixture_live(void) { return allocated - freed; }
static char *result(void) {
    if (mode == 1) return NULL;
    char *p;
    if (mode == 2) { p = malloc(2); assert(p); p[0] = (char)255; p[1] = 0; }
    else if (mode == 3) { size_t n = 8 * 1024 * 1024 + 1; p = malloc(n + 1); assert(p); memset(p, 'x', n); p[n] = 0; }
    else { p = strdup("{\"owned\":true}"); assert(p); }
    ++allocated; return p;
}
static void poll_now(int32_t (*poll)(void *), void *ctx) {
    assert(poll && ctx && poll(ctx) == 0);
    if (mode == 4) { indexed_fixture_cancel(ctx); assert(poll(ctx) != 0); }
}
uint64_t fcb_atlas_create(void) { ++calls; return handle; }
char *fcb_atlas_open_cancelable(uint64_t h, const char *root, uint64_t files, int32_t (*poll)(void *), void *ctx) {
    assert(h == handle && !strcmp(root, "/repo") && files == 20000); ++calls; poll_now(poll, ctx); return result();
}
char *fcb_atlas_open_with_policy_cancelable(uint64_t h, const char *root, uint64_t files,
        uint64_t selected_policy, int32_t (*poll)(void *), void *ctx) {
    assert(selected_policy <= 1); policy = selected_policy;
    return fcb_atlas_open_cancelable(h, root, files, poll, ctx);
}
char *fcb_atlas_open_directory_with_policy_cancelable(uint64_t h, const char *root,
        const uint8_t *directory, uint64_t length, uint64_t files,
        uint64_t selected_policy, int32_t (*poll)(void *), void *ctx) {
    const uint8_t expected[] = {122, 255, 92, 45};
    assert(directory && length == sizeof(expected) && !memcmp(directory, expected, sizeof(expected)));
    directory_length = length;
    return fcb_atlas_open_with_policy_cancelable(h, root, files, selected_policy, poll, ctx);
}
char *fcb_atlas_open_file_with_policy_cancelable(uint64_t h, const char *root,
        const uint8_t *file, uint64_t length, uint64_t files,
        uint64_t selected_policy, int32_t (*poll)(void *), void *ctx) {
    const uint8_t expected[] = {122, 255, 92, 45, 47, 97, 46, 114, 115};
    assert(h == handle && root && !strcmp(root, "/repo") && files == 1 && selected_policy <= 1);
    assert(file && length == sizeof(expected) && !memcmp(file, expected, sizeof(expected)));
    file_length = length; policy = selected_policy; ++calls; poll_now(poll, ctx); return result();
}
char *fcb_atlas_index_begin(uint64_t h, uint64_t g, uint64_t files, uint64_t per_file, uint64_t bytes, uint64_t grams) {
    assert(h == handle && g == 1 && files == 4096 && per_file == 32 * 1024 * 1024 && bytes == 32 * 1024 * 1024 && grams == 2 * 1024 * 1024);
    ++calls; return result();
}
char *fcb_atlas_index_begin_scoped(uint64_t h, uint64_t g, uint64_t files, uint64_t per_file,
                                  uint64_t bytes, uint64_t grams, const char *extensions,
                                  const char *filenames, uint64_t path_kind, const char *path) {
    if (g == 1 || g == 2) {
        assert(!extensions && !filenames && path_kind == 0 && !path);
    } else if (g == 3) {
        assert(extensions && !strcmp(extensions, "rs") && filenames && !filenames[0]);
        assert(path_kind == 2 && path && !strcmp(path, "zz-last.rs"));
    } else if (g == 4) {
        assert(extensions && !extensions[0] && filenames && !filenames[0]);
        assert(path_kind == 1 && path && !strcmp(path, "src"));
    } else if (g == 5) {
        assert(!extensions && !filenames && path_kind == 3 && path && !strcmp(path, "612e7273,ff2e7273"));
    } else {
        assert(g == 6 && !extensions && !filenames && path_kind == 3 && path && !path[0]);
    }
    return fcb_atlas_index_begin(h, 1, files, per_file, bytes, grams);
}
char *fcb_atlas_index_step_cancelable(uint64_t h, uint64_t g, int32_t (*poll)(void *), void *ctx) {
    assert(h == handle && g == 1); ++calls; poll_now(poll, ctx); return result();
}
char *fcb_atlas_search_indexed_begin(uint64_t h, uint64_t g, uint64_t index, const char *needle, uint64_t hits, uint64_t bytes) {
    assert(h == handle && g == 44 && index == 1 && !strcmp(needle, "exact text") && hits == 1000 && bytes == 32 * 1024 * 1024);
    ++calls; return result();
}
char *fcb_atlas_search_indexed_begin_regex(uint64_t h, uint64_t g, uint64_t index, const char *pattern,
                                         const char *extensions, const char *filenames,
                                         uint64_t path_kind, const char *path, uint64_t skip,
                                         uint64_t hits, uint64_t bytes, uint64_t transitions) {
    assert(h == handle && index == UINT64_C(9007199254740993) && pattern && !strcmp(pattern, "x|[0-9]+"));
    assert(hits == 64 && bytes == 32 * 1024 * 1024 && transitions == UINT64_C(1073741824));
    if (g == UINT64_C(9007199254740994)) {
        assert(!extensions && !filenames && path_kind == 0 && !path && skip == 64);
    } else {
        assert(g == UINT64_C(9007199254740995) && extensions && !strcmp(extensions, "rs"));
        assert(filenames && !filenames[0] && path_kind == 1 && path && !strcmp(path, "src") && skip == 128);
    }
    ++calls; return result();
}
char *fcb_atlas_search_indexed_begin_scoped(uint64_t h, uint64_t g, uint64_t index, const char *needle,
                                         const char *extensions, const char *filenames, uint64_t hits, uint64_t bytes) {
    assert(extensions && filenames);
    if (g == 45) assert(!strcmp(extensions, "rs") && !strcmp(filenames, "cargo.lock,cargo.toml,rust-toolchain,rust-toolchain.toml"));
    else assert(g == 46 && !extensions[0] && !filenames[0]);
    return fcb_atlas_search_indexed_begin(h, 44, index, needle, hits, bytes);
}
char *fcb_atlas_search_indexed_begin_path_scoped(uint64_t h, uint64_t g, uint64_t index, const char *needle,
                                               const char *extensions, const char *filenames,
                                               uint64_t path_kind, const char *path, uint64_t hits, uint64_t bytes) {
    if (g == 47) {
        assert(path_kind == 1 && path && !strcmp(path, "src"));
        assert(!extensions && !filenames);
    } else {
        assert(g == 48 && path_kind == 2 && path && !strcmp(path, "src/exact.rs"));
        assert(extensions && !strcmp(extensions, "rs") && filenames && !filenames[0]);
    }
    return fcb_atlas_search_indexed_begin(h, 44, index, needle, hits, bytes);
}
char *fcb_atlas_search_indexed_begin_matching(uint64_t h, uint64_t g, uint64_t index, const char *needle,
                                            const char *extensions, const char *filenames,
                                            uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                            uint64_t hits, uint64_t bytes) {
    if (g == 49) {
        assert(case_sensitive == 0 && path_kind == 0 && !path && !extensions && !filenames);
    } else if (g == 50) {
        assert(case_sensitive == 0 && path_kind == 2 && path && !strcmp(path, "src/exact.rs"));
        assert(extensions && !strcmp(extensions, "rs") && filenames && !filenames[0]);
    } else {
        assert(g == 51 && case_sensitive == 1 && path_kind == 1 && path && !strcmp(path, "src"));
        assert(!extensions && !filenames);
    }
    return fcb_atlas_search_indexed_begin(h, 44, index, needle, hits, bytes);
}
char *fcb_atlas_search_indexed_begin_counted_matching(uint64_t h, uint64_t g, uint64_t index, const char *needle,
                                                    const char *extensions, const char *filenames,
                                                    uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                                    uint64_t hits, uint64_t bytes) {
    if (g == 60) {
        assert(case_sensitive == 0 && !extensions && !filenames && path_kind == 0 && !path);
        return fcb_atlas_search_indexed_begin(h, 44, index, needle, hits, bytes);
    }
    assert(case_sensitive == 1);
    if (g == 54) {
        assert(!extensions && !filenames && path_kind == 0 && !path);
    } else if (g == 55) {
        assert(extensions && !strcmp(extensions, "rs") && filenames && !filenames[0]);
        assert(path_kind == 2 && path && !strcmp(path, "src/exact.rs"));
    } else if (g == 56) {
        assert(!extensions && !filenames && path_kind == 1 && path && !strcmp(path, "src"));
    } else if (g == 57) {
        assert(!extensions && !filenames && path_kind == 3 && path && !strcmp(path, "612e7273,ff2e7273"));
    } else if (g == 58) {
        assert(!extensions && !filenames && path_kind == 3 && path && !path[0]);
    } else {
        assert(g == 59 && extensions && !extensions[0] && filenames && !filenames[0] && path_kind == 0 && !path);
    }
    return fcb_atlas_search_indexed_begin(h, 44, index, needle, hits, bytes);
}
char *fcb_atlas_search_indexed_begin_expression(uint64_t h, uint64_t g, uint64_t index, const char *expression,
                                               const char *extensions, const char *filenames,
                                               uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                               uint64_t hits, uint64_t bytes) {
    assert(h == handle && index == 1 && expression && !strcmp(expression, "\"exact text\" required -excluded lang:rs"));
    assert(hits == 1000 && bytes == 256 * 1024 * 1024);
    if (g == 52) {
        assert(case_sensitive == 1 && path_kind == 0 && !path && !extensions && !filenames);
    } else {
        assert(g == 53 && case_sensitive == 0 && path_kind == 1 && path && !strcmp(path, "src"));
        assert(extensions && !strcmp(extensions, "rs") && filenames && !filenames[0]);
    }
    ++calls; return result();
}
char *fcb_atlas_search_indexed_begin_counted_expression(uint64_t h, uint64_t g, uint64_t index, const char *expression,
                                                      const char *extensions, const char *filenames,
                                                      uint64_t path_kind, const char *path, uint64_t case_sensitive,
                                                      uint64_t hits, uint64_t bytes) {
    assert(g == 62 || g == 63);
    return fcb_atlas_search_indexed_begin_expression(h, g == 62 ? 52 : 53, index, expression,
        extensions, filenames, path_kind, path, case_sensitive, hits, bytes);
}
char *fcb_atlas_structure_indexed_begin(uint64_t h, uint64_t g, uint64_t index, uint64_t search_mode,
                                       uint64_t name_mode, const char *needle, const char *extensions,
                                       const char *filenames, uint64_t path_kind, const char *path,
                                       uint64_t hits, uint64_t bytes) {
    assert(h == handle && index == 1 && needle && !strcmp(needle, "SomeName"));
    assert(hits == 1000 && bytes == 32 * 1024 * 1024);
    if (g == 70) {
        assert(search_mode == 1 && name_mode == 1 && !extensions && !filenames && path_kind == 0 && !path);
    } else if (g == 71) {
        assert(search_mode == 2 && name_mode == 2 && extensions && !strcmp(extensions, "md"));
        assert(filenames && !filenames[0] && path_kind == 1 && path && !strcmp(path, "docs"));
    } else {
        assert(g == 72 && search_mode == 4 && name_mode == 0 && !extensions && !filenames);
        assert(path_kind == 2 && path && !strcmp(path, "src/exact.rs"));
    }
    ++calls; return result();
}
char *fcb_atlas_structure_indexed_begin_matching(uint64_t h, uint64_t g, uint64_t index, uint64_t search_mode,
        uint64_t name_mode, const char *needle, const char *extensions, const char *filenames,
        uint64_t path_kind, const char *path, uint64_t case_sensitive, uint64_t hits, uint64_t bytes) {
    if (case_sensitive == 1) {
        return fcb_atlas_structure_indexed_begin(h, g, index, search_mode, name_mode, needle,
            extensions, filenames, path_kind, path, hits, bytes);
    }
    assert(h == handle && index == 1 && case_sensitive == 0);
    assert(needle && !strcmp(needle, "SomeName") && !extensions && !filenames);
    assert(hits == 1000 && bytes == 32 * 1024 * 1024);
    if (g == 73) {
        assert(search_mode == 4 && name_mode == 0 && path_kind == 2 && path && !strcmp(path, "src/exact.rs"));
    } else {
        assert(g == 74 && search_mode == 1 && name_mode == 1 && path_kind == 0 && !path);
    }
    ++calls; return result();
}
char *fcb_atlas_structure_indexed_begin_window_matching(uint64_t h, uint64_t g, uint64_t index,
        uint64_t search_mode, uint64_t name_mode, const char *needle, const char *extensions,
        const char *filenames, uint64_t path_kind, const char *path, uint64_t case_sensitive,
        uint64_t count_all, uint64_t skip, uint64_t hits, uint64_t bytes) {
    assert(h == handle && index == 1);
    assert(needle && !strcmp(needle, "SomeName") && !extensions && !filenames && path_kind == 0 && !path);
    assert(hits == 1000 && bytes == 32 * 1024 * 1024);
    if (g == 85) {
        assert(search_mode == 2 && name_mode == 2 && case_sensitive == 0 && count_all == 1 && skip == 1000);
    } else {
        assert(search_mode == 4 && name_mode == 0);
        if (g == 83) assert(case_sensitive == 0 && count_all == 1 && skip == 1000);
        else assert(g == 84 && case_sensitive == 1 && count_all == 0 && skip == 0);
    }
    ++calls; return result();
}
char *fcb_atlas_structure_indexed_begin_window(uint64_t h, uint64_t g, uint64_t index,
        uint64_t search_mode, uint64_t name_mode, const char *needle, const char *extensions,
        const char *filenames, uint64_t path_kind, const char *path, uint64_t count_all, uint64_t skip,
        uint64_t hits, uint64_t bytes) {
    return fcb_atlas_structure_indexed_begin_window_matching(h, g, index, search_mode, name_mode, needle,
        extensions, filenames, path_kind, path, 1, count_all, skip, hits, bytes);
}
char *fcb_atlas_search_indexed_begin_window(uint64_t h, uint64_t g, uint64_t index, const char *query,
        const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
        uint64_t case_sensitive, uint64_t expression, uint64_t count_all, uint64_t skip,
        uint64_t hits, uint64_t bytes) {
    assert(h == handle && index == 1 && hits == 1000 && query);
    if (g == 80) {
        assert(!strcmp(query, "exact text") && !extensions && !filenames && path_kind == 0 && !path);
        assert(case_sensitive == 1 && expression == 0 && count_all == 1 && skip == 1000);
        assert(bytes == 32 * 1024 * 1024);
    } else if (g == 81) {
        assert(!strcmp(query, "\"exact text\" required -excluded lang:rs"));
        assert(extensions && !strcmp(extensions, "rs") && filenames && !filenames[0]);
        assert(path_kind == 1 && path && !strcmp(path, "src"));
        assert(case_sensitive == 0 && expression == 1 && count_all == 0 && skip == 2000);
        assert(bytes == 256 * 1024 * 1024);
    } else {
        assert(g == 82 && !strcmp(query, "exact text") && !extensions && !filenames);
        assert(path_kind == 3 && path && !strcmp(path, "612e7273,ff2e7273"));
        assert(case_sensitive == 0 && expression == 0 && count_all == 0 && skip == 0);
        assert(bytes == 32 * 1024 * 1024);
    }
    ++calls; return result();
}
char *fcb_atlas_search_step_cancelable(uint64_t h, uint64_t g, int32_t (*poll)(void *), void *ctx) {
    assert(h == handle && g == 44); ++calls; poll_now(poll, ctx); return result();
}
char *fcb_atlas_search_page(uint64_t h, uint64_t g, uint64_t start, uint64_t limit) {
    assert(h == handle && g == 44 && start == 64 && limit == 128); ++calls; return result();
}
char *fcb_atlas_index_open_reader(uint64_t h, uint64_t reader, uint64_t index, uint64_t file, uint64_t revision) {
    assert(h == handle && reader == UINT64_C(9007199254740999) && index == 1 && file == 321 && revision == 1);
    ++calls; return result();
}
uint8_t fcb_atlas_close(uint64_t h) { assert(h == handle); ++calls; return 1; }
void fcb_free_string(char *p) { if (p) { ++freed; free(p); } }

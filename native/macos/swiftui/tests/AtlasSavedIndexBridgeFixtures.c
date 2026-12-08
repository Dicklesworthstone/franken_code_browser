#include "fcb_saved_repository.h"
#include <assert.h>
#include <stdlib.h>
#include <string.h>

/* Public-header-checked foreign boundary. These responses test Swift marshaling
 * and ownership; real archive/posting behavior is exercised in saved_sessions_tests. */
static uint64_t calls[38];
static int result_mode;
void fixture_saved_index_mode(int mode) { result_mode = mode; }
uint64_t fixture_saved_index_count(uint64_t index) { assert(index < 38); return calls[index]; }
static char *reply(void) {
    if (result_mode == 1) return NULL;
    if (result_mode == 2) { char *p = malloc(2); assert(p); p[0] = (char)0xff; p[1] = 0; return p; }
    size_t length = result_mode == 3 ? 8 * 1024 * 1024 + 1 : (result_mode == 4 ? 0 : 2);
    char *p = malloc(length + 1); assert(p); memset(p, 'x', length); p[length] = 0;
    if (length == 2) { p[0] = '{'; p[1] = '}'; }
    return p;
}
void fcb_free_string(char *pointer) { assert(pointer); calls[6]++; free(pointer); }
uint64_t fcb_saved_create(void) { calls[0]++; return UINT64_MAX - 10; }
char *fcb_saved_attach_index(uint64_t handle, uint64_t generation, const char *path, const char *pin) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(path && strcmp(path, "/index-e\xcc\x81.fcbd") == 0);
    assert(pin && strlen(pin) == 64);
    for (size_t i = 0; i < 64; ++i) { assert(pin[i] == 'a'); }
    calls[1]++; return reply();
}
char *fcb_saved_detach_index(uint64_t handle, uint64_t generation) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9); calls[2]++; return reply();
}
char *fcb_saved_build_index(uint64_t handle, uint64_t operation, const char *destination,
    uint64_t file_bytes, uint64_t source_bytes, uint64_t grams) {
    assert(handle == UINT64_MAX - 10 && operation == UINT64_MAX - 9);
    assert(destination && strcmp(destination, "/index-e\xcc\x81.fcbd") == 0);
    assert((file_bytes == 262144 && source_bytes == 67108864 && grams == 2097152)
        || (file_bytes == 0 && source_bytes == 0 && grams == 0));
    calls[18]++; return reply();
}
char *fcb_saved_index_build_receipt(uint64_t handle, uint64_t operation) {
    assert(handle == UINT64_MAX - 10 && operation == UINT64_MAX - 9); calls[19]++; return reply();
}
char *fcb_saved_refresh_index(uint64_t handle, uint64_t operation,
    const char *archive, const char *index, const char *pin, uint64_t page_bytes,
    const char *destination, uint64_t file_bytes, uint64_t source_bytes, uint64_t grams) {
    assert(handle == UINT64_MAX - 10 && operation == UINT64_MAX - 9);
    assert(archive && strcmp(archive, "/prior-e\xcc\x81.fcbs") == 0);
    assert(index && strcmp(index, "/prior-e\xcc\x81.fcbd") == 0);
    assert(pin && strlen(pin) == 64);
    for (size_t i = 0; i < 64; ++i) { assert(pin[i] == 'a'); }
    assert(page_bytes == 25165824);
    assert(destination && strcmp(destination, "/index-e\xcc\x81.fcbd") == 0);
    assert(file_bytes == 262144 && source_bytes == 67108864 && grams == 2097152);
    calls[29]++; return reply();
}
char *fcb_saved_open_with_catalog(uint64_t handle, const char *archive,
    const char *catalog, const char *pin) {
    assert(handle == UINT64_MAX - 10);
    assert(archive && strcmp(archive, "/catalog-e\xcc\x81.fcbs") == 0);
    assert(catalog && strcmp(catalog, "/catalog-e\xcc\x81.fcbc") == 0);
    assert(pin && strlen(pin) == 64);
    for (size_t i = 0; i < 64; ++i) { assert(pin[i] == 'a'); }
    calls[30]++; return reply();
}
char *fcb_saved_write_catalog(uint64_t handle, uint64_t operation, const char *destination) {
    assert(handle == UINT64_MAX - 10 && operation == UINT64_MAX - 9);
    assert(destination && strcmp(destination, "/catalog-e\xcc\x81.fcbc") == 0);
    calls[31]++; return reply();
}
char *fcb_saved_catalog_receipt(uint64_t handle, uint64_t operation) {
    assert(handle == UINT64_MAX - 10 && operation == UINT64_MAX - 9);
    calls[32]++; return reply();
}
char *fcb_saved_info(uint64_t handle) { assert(handle == UINT64_MAX - 10); calls[3]++; return reply(); }
uint8_t fcb_saved_cancel(uint64_t handle) { assert(handle == UINT64_MAX - 10); calls[4]++; return 1; }
uint8_t fcb_saved_close(uint64_t handle) { assert(handle == UINT64_MAX - 10); calls[5]++; return 1; }

#define STUB2(name) char *name(uint64_t a, uint64_t b) { (void)a; (void)b; abort(); }
#define STUB3(name) char *name(uint64_t a, uint64_t b, uint64_t c) { (void)a; (void)b; (void)c; abort(); }
#define STUB4(name) char *name(uint64_t a, uint64_t b, uint64_t c, uint64_t d) { (void)a; (void)b; (void)c; (void)d; abort(); }
char *fcb_saved_open(uint64_t a, const char *b) { (void)a; (void)b; abort(); }
STUB3(fcb_saved_members)
char *fcb_saved_search(uint64_t a, uint64_t b, const char *c, uint64_t d) { (void)a; (void)b; (void)c; (void)d; abort(); }
char *fcb_saved_search_counted(uint64_t handle, uint64_t generation, const char *needle, uint64_t matches) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(needle && strcmp(needle, "e\xcc\x81") == 0 && (matches == 0 || matches == 4096));
    calls[7]++; return reply();
}
char *fcb_saved_search_matching(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t case_sensitive, uint64_t count_all_matches, uint64_t matches) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(needle && strcmp(needle, "e\xcc\x81") == 0);
    if (calls[9] == 0) { assert(case_sensitive == 0 && count_all_matches == 0 && matches == 4096); }
    else if (calls[9] == 2) { assert(case_sensitive == 1 && count_all_matches == 1 && matches == 4096); }
    else { assert(case_sensitive == 0 && count_all_matches == 1 && matches == 0); }
    calls[9]++; return reply();
}
static void check_raw_query(uint64_t handle, uint64_t generation, const uint8_t *needle,
    uint64_t needle_bytes, uint64_t counted, uint64_t matches, uint64_t skipped) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(needle && (needle_bytes == 3 || needle_bytes == 1024));
    if (needle_bytes == 3) { assert(needle[0] == 0xff && needle[1] == 0 && needle[2] == 0x61); }
    else { for (size_t i = 0; i < 1024; ++i) { assert(needle[i] == 0); } }
    assert(counted <= 1 && (matches == 4096 || (matches == 0 && counted == 1)));
    assert(skipped == UINT64_MAX - 1);
}
char *fcb_saved_search_raw_page(uint64_t handle, uint64_t generation, const uint8_t *needle,
    uint64_t needle_bytes, uint64_t counted, uint64_t matches, uint64_t skipped) {
    check_raw_query(handle, generation, needle, needle_bytes, counted, matches, skipped);
    calls[33]++; return reply();
}
char *fcb_saved_search_raw_scoped_page(uint64_t handle, uint64_t generation, const uint8_t *needle,
    uint64_t needle_bytes, uint64_t counted, uint64_t matches, uint64_t skipped,
    uint64_t scope, const uint8_t *path, uint64_t path_bytes) {
    const uint8_t expected[] = {'s', 'r', 'c', '/', 0xff};
    check_raw_query(handle, generation, needle, needle_bytes, counted, matches, skipped);
    assert(scope == 2 && path && path_bytes == sizeof(expected));
    assert(memcmp(path, expected, sizeof(expected)) == 0);
    calls[34]++; return reply();
}
char *fcb_saved_search_regex_scoped_page(uint64_t handle, uint64_t generation, const char *pattern,
    uint64_t matches, uint64_t scan_bytes, uint64_t skip, uint64_t scope,
    const uint8_t *path, uint64_t path_bytes) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(pattern && strcmp(pattern, "a.+b") == 0);
    assert(matches == 128 && scan_bytes == 268435456 && skip == UINT64_MAX - 1);
    if (scope == 0) {
        assert(!path && !path_bytes);
    } else {
        const uint8_t expected[] = {'s','r','c','/',0xff};
        assert(scope == 2 && path && path_bytes == sizeof(expected));
        assert(memcmp(path, expected, sizeof(expected)) == 0);
    }
    calls[35]++; return reply();
}
STUB4(fcb_saved_results)
STUB2(fcb_saved_clear_results)
STUB4(fcb_saved_open_hit_reader)
char *fcb_saved_expression_search(uint64_t a, uint64_t b, const char *c, uint64_t d, uint64_t e) {
    (void)a; (void)b; (void)c; (void)d; (void)e; abort();
}
char *fcb_saved_expression_search_counted(uint64_t handle, uint64_t generation, const char *query,
    uint64_t matches, uint64_t bytes) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(query && strcmp(query, "e\xcc\x81 path:src/") == 0 && (matches == 0 || matches == 4096));
    assert(bytes == 67108864); calls[8]++; return reply();
}
char *fcb_saved_expression_search_matching(uint64_t handle, uint64_t generation, const char *query,
    uint64_t case_sensitive, uint64_t count_all_matches, uint64_t matches, uint64_t bytes) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(strcmp(query, "e\xcc\x81 path:src/") == 0);
    assert(case_sensitive <= 1 && count_all_matches <= 1);
    if (calls[20] == 0) { assert(case_sensitive == 0 && count_all_matches == 0 && matches == 4096); }
    else if (calls[20] == 2) { assert(case_sensitive == 1 && count_all_matches == 1 && matches == 4096); }
    else { assert(case_sensitive == 0 && count_all_matches == 1 && matches == 0); }
    assert(bytes == 67108864); calls[20]++; return reply();
}
STUB4(fcb_saved_expression_results)
STUB2(fcb_saved_clear_expression)
STUB4(fcb_saved_open_expression_hit_reader)
STUB4(fcb_saved_prepare_relationships)
char *fcb_saved_relationships(uint64_t handle, uint64_t generation, uint64_t direction,
    uint64_t member, uint64_t start, uint64_t limit) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(direction >= 3 && direction <= 5 && member == 65535 && start == 4096 && limit == 128);
    calls[36]++; return reply();
}
char *fcb_saved_relationships_path(uint64_t handle, uint64_t generation,
    uint64_t source, uint64_t target, uint64_t start, uint64_t limit) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(source == 65535 && target == 0 && start == 4096 && limit == 128);
    calls[37]++; return reply();
}
STUB2(fcb_saved_clear_relationships)
STUB3(fcb_saved_open_member_reader)
char *fcb_saved_open_relationship_reader(uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e) {
    (void)a; (void)b; (void)c; (void)d; (void)e; abort();
}
char *fcb_saved_prepare_imports(uint64_t handle, uint64_t generation, uint64_t links, uint64_t bytes) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(links == 4096 && bytes == 33554432); calls[10]++; return reply();
}
char *fcb_saved_imports(uint64_t handle, uint64_t generation, uint64_t direction,
    uint64_t member, uint64_t start, uint64_t limit) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(direction == 2 && member == 65535 && start == 4096 && limit == 128); calls[11]++; return reply();
}
char *fcb_saved_imports_path(uint64_t handle, uint64_t generation,
    uint64_t source, uint64_t target, uint64_t start, uint64_t limit) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(source == 65535 && target == 0 && start == 4096 && limit == 128);
    calls[28]++; return reply();
}
char *fcb_saved_clear_imports(uint64_t handle, uint64_t generation) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9); calls[12]++; return reply();
}
char *fcb_saved_open_import_reader(uint64_t handle, uint64_t reader, uint64_t generation, uint64_t id, uint64_t side) {
    assert(handle == UINT64_MAX - 10 && reader == UINT64_MAX - 8 && generation == UINT64_MAX - 9);
    assert(id == 4096 && side == 1); calls[13]++; return reply();
}
/* The production transport also contains these independent capabilities. Keep
 * every referenced symbol header-checked even when this fixture does not use it. */
char *fcb_saved_structure_search_matching(uint64_t handle, uint64_t generation, uint64_t mode,
    uint64_t name_mode, const char *query, uint64_t case_sensitive, uint64_t count_all_matches,
    uint64_t matches, uint64_t bytes) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(query && ((mode == 2 && name_mode == 2 && strcmp(query, "CAFÉ") == 0)
        || (mode == 4 && name_mode == 0 && strcmp(query, "E\xcc\x81") == 0)));
    assert(case_sensitive == 0 && count_all_matches == 1 && matches == 4096 && bytes == 67108864);
    calls[24]++; return reply();
}
STUB4(fcb_saved_structure_results)
STUB2(fcb_saved_clear_structure)
STUB4(fcb_saved_open_structure_hit_reader)
STUB4(fcb_saved_document_images_authorize)
char *fcb_saved_document_image_prepare(uint64_t a, uint64_t b, uint64_t c, uint64_t d, uint64_t e, uint64_t f) {
    (void)a; (void)b; (void)c; (void)d; (void)e; (void)f; abort();
}
char *fcb_saved_path_search(uint64_t handle, uint64_t generation, const uint8_t *query, uint64_t length,
    uint64_t mode, uint64_t match_case, uint64_t results, uint64_t work) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(query && length == 3 && query[0] == 255 && query[1] == '/' && query[2] == 'a');
    assert(mode == 1 && match_case == 0 && results == 256 && work == UINT64_C(4294967296));
    calls[14]++; return reply();
}
char *fcb_saved_path_results(uint64_t handle, uint64_t generation, uint64_t start, uint64_t limit) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(start == 256 && limit == 128); calls[15]++; return reply();
}
char *fcb_saved_clear_paths(uint64_t handle, uint64_t generation) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9); calls[16]++; return reply();
}
char *fcb_saved_open_path_hit_reader(uint64_t handle, uint64_t reader, uint64_t generation, uint64_t hit) {
    assert(handle == UINT64_MAX - 10 && reader == UINT64_MAX - 8 && generation == UINT64_MAX - 9 && hit == 256);
    calls[17]++; return reply();
}

/* Offsets stay full-width UInt64 across Swift/C and are independent of IDs. */
char *fcb_saved_search_page(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t case_sensitive, uint64_t count_all_matches, uint64_t matches, uint64_t skipped) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(needle && strcmp(needle, "e\xcc\x81") == 0);
    assert(case_sensitive == 0 && count_all_matches == 1 && matches == 4096);
    assert(skipped == UINT64_C(9007199254740993)); calls[21]++; return reply();
}
char *fcb_saved_expression_search_page(uint64_t handle, uint64_t generation, const char *query,
    uint64_t case_sensitive, uint64_t count_all_matches, uint64_t matches, uint64_t bytes, uint64_t skipped) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(query && strcmp(query, "e\xcc\x81 path:src/") == 0);
    assert(case_sensitive == 1 && count_all_matches == 0 && matches == 4096);
    assert(bytes == 67108864 && skipped == UINT64_MAX); calls[22]++; return reply();
}
char *fcb_saved_structure_search_matching_page(uint64_t handle, uint64_t generation, uint64_t mode,
    uint64_t name_mode, const char *query, uint64_t case_sensitive, uint64_t count_all_matches,
    uint64_t matches, uint64_t bytes, uint64_t skipped) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(query && mode == 4 && name_mode == 0);
    assert((case_sensitive == 1 && strcmp(query, "e\xcc\x81") == 0)
        || (case_sensitive == 0 && strcmp(query, "E\xcc\x81") == 0));
    assert(count_all_matches == 1);
    assert(matches == 4096 && bytes == 67108864 && skipped == UINT64_C(9007199254740993));
    calls[23]++; return reply();
}

char *fcb_saved_structure_search_scoped_page(uint64_t handle, uint64_t generation, uint64_t mode,
    uint64_t name_mode, const char *needle, uint64_t match_case, uint64_t count_all, uint64_t matches,
    uint64_t bytes, uint64_t skip, uint64_t scope, const uint8_t *path, uint64_t length) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(mode == 4 && name_mode == 0 && strcmp(needle, "target") == 0);
    assert(match_case == 0 && count_all == 1 && matches == 100 && bytes == 200);
    assert(path && length == 2 && path[0] == 's' && path[1] == 0xff);
    assert((scope == 2 && skip == 0) || (scope == 1 && skip == UINT64_MAX));
    calls[25]++; return reply();
}

/* Shared raw scopes preserve arbitrary path bytes and full-width offsets. */
char *fcb_saved_search_scoped_page(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t case_sensitive, uint64_t count_all_matches, uint64_t matches, uint64_t skipped,
    uint64_t scope, const uint8_t *path, uint64_t path_bytes) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(needle && strcmp(needle, "e\xcc\x81") == 0);
    assert(case_sensitive == 0 && count_all_matches == 1 && matches == 4096);
    assert(skipped == UINT64_C(9007199254740993));
    if (scope == 0) { assert(path == NULL && path_bytes == 0); }
    else { assert(scope == 1 && path && path_bytes == 2 && path[0] == 's' && path[1] == 0xff); }
    calls[26]++; return reply();
}
char *fcb_saved_expression_search_scoped_page(uint64_t handle, uint64_t generation, const char *query,
    uint64_t case_sensitive, uint64_t count_all_matches, uint64_t matches, uint64_t bytes, uint64_t skipped,
    uint64_t scope, const uint8_t *path, uint64_t path_bytes) {
    assert(handle == UINT64_MAX - 10 && generation == UINT64_MAX - 9);
    assert(query && strcmp(query, "e\xcc\x81 path:src/") == 0);
    assert(case_sensitive == 1 && count_all_matches == 0 && matches == 4096);
    assert(bytes == 67108864 && skipped == UINT64_MAX);
    if (scope == 0) { assert(path == NULL && path_bytes == 0); }
    else { assert(scope == 2 && path && path_bytes == 4 && memcmp(path, "s\xff/a", 4) == 0); }
    calls[27]++; return reply();
}

// Fixed ABI fixture: no Rust discovery, filesystem scan, or source parser.
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <assert.h>
#include <stdbool.h>
static char *response;
static unsigned calls, allocated, freed;
static uint64_t requested_policy, requested_directory_length;
static uint8_t requested_directory[2048];
static uint64_t requested_file_length;
static uint8_t requested_file[2048];
static int cancel_during_call;
extern void project_fixture_cancel(void *);
void project_fixture_set(const char *json, int cancel) {
    free(response); response = json ? strdup(json) : NULL;
    calls = allocated = freed = 0; cancel_during_call = cancel;
    requested_policy = UINT64_MAX; requested_directory_length = 0;
    requested_file_length = 0;
}
unsigned project_fixture_count(unsigned kind) { return kind == 0 ? calls : (kind == 1 ? allocated : freed); }
uint64_t project_fixture_policy(void) { return requested_policy; }
uint64_t project_fixture_directory_length(void) { return requested_directory_length; }
uint8_t project_fixture_directory_byte(uint64_t index) {
    assert(index < requested_directory_length);
    return requested_directory[index];
}
uint64_t project_fixture_file_length(void) { return requested_file_length; }
uint8_t project_fixture_file_byte(uint64_t index) {
    assert(index < requested_file_length);
    return requested_file[index];
}
static char *metadata_reply(const char *root, uint64_t limit, uint64_t policy,
        int32_t (*poll)(void *), void *context) {
    ++calls; requested_policy = policy;
    assert(policy <= 1);
    assert(strcmp(root, "/project") == 0 && limit == (requested_file_length ? 1 : 20000) && poll && context);
    assert(poll(context) == 0);
    if (cancel_during_call) { project_fixture_cancel(context); assert(poll(context) != 0); }
    if (!response) return NULL;
    ++allocated; return strdup(response);
}
char *fcb_project_catalog_with_policy_cancelable(const char *root, uint64_t limit, uint64_t policy,
        int32_t (*poll)(void *), void *context) {
    requested_directory_length = 0;
    requested_file_length = 0;
    return metadata_reply(root, limit, policy, poll, context);
}
char *fcb_project_directory_catalog_cancelable(const char *root, const uint8_t *directory,
        uint64_t directory_len, uint64_t limit, uint64_t policy, int32_t (*poll)(void *), void *context) {
    assert(directory && directory_len > 0 && directory_len <= sizeof requested_directory);
    memcpy(requested_directory, directory, (size_t)directory_len);
    requested_directory_length = directory_len;
    requested_file_length = 0;
    return metadata_reply(root, limit, policy, poll, context);
}
char *fcb_project_file_catalog_cancelable(const char *root, const uint8_t *file,
        uint64_t file_len, uint64_t limit, uint64_t policy, int32_t (*poll)(void *), void *context) {
    assert(file && file_len > 0 && file_len <= sizeof requested_file);
    memcpy(requested_file, file, (size_t)file_len);
    requested_file_length = file_len; requested_directory_length = 0;
    return metadata_reply(root, limit, policy, poll, context);
}
void fcb_free_string(char *p) { if (p) { ++freed; free(p); } }
// Referenced by the unchanged compatibility/source operations. Calling any
// of them from catalogReport is a regression, not permitted fixture behavior.
char *fcb_project_catalog_cancelable(const char *r, uint64_t n, int32_t (*p)(void *), void *c) {
    (void)r; (void)n; (void)p; (void)c; assert(0 && "policy-unaware metadata catalog used"); return NULL;
}
char *fcb_atlas_layout_cancelable(const char *r, int32_t (*p)(void *), void *c) {
    (void)r; (void)p; (void)c; assert(0 && "legacy catalog unexpectedly used"); return NULL;
}
char *fcb_project_read_file_cancelable(const char *r, const char *path, int32_t (*p)(void *), void *c) {
    (void)r; (void)path; (void)p; (void)c; assert(0 && "source read during metadata open"); return NULL;
}
char *fcb_project_source_document_cancelable(uint64_t h, const char *r, const char *path,
        uint8_t *k, int32_t (*p)(void *), void *c) {
    (void)h; (void)r; (void)path; (void)k; (void)p; (void)c; assert(0 && "source cache used during metadata open"); return NULL;
}
uint8_t *fcb_source_cache_get(uint64_t h, const char *k, uint64_t *n) {
    (void)h; (void)k; (void)n; assert(0 && "artifact read during metadata open"); return NULL;
}
void fcb_source_cache_free(uint8_t *p, uint64_t n) { (void)p; (void)n; assert(0 && "artifact release during metadata open"); }
bool fcb_source_cache_put(uint64_t h, const char *k, const uint8_t *p, uint64_t n) {
    (void)h; (void)k; (void)p; (void)n; assert(0 && "artifact write during metadata open"); return false;
}
bool fcb_source_cache_repair(uint64_t h, const char *k, const uint8_t *p, uint64_t n) {
    (void)h; (void)k; (void)p; (void)n; assert(0 && "artifact repair during metadata open"); return false;
}

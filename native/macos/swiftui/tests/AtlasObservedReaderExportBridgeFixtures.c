/* The production Swift transport links this fixture instead of the Rust
 * writer. It proves ABI/lifetime/freeing only, not filesystem behavior. */
#include "../../../../crates/fcb-bridge/include/fcb_observed_reader.h"
#include <assert.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

static char *owned;
static uint32_t calls, allocations, frees;
static int32_t mode;
extern void observed_export_fixture_cancel(void *context);

void observed_export_fixture_reset(void) {
    assert(owned == NULL && allocations == frees);
    calls = allocations = frees = 0; mode = 0;
}
void observed_export_fixture_mode(int32_t value) { mode = value; }
uint32_t observed_export_fixture_calls(void) { return calls; }
uint32_t observed_export_fixture_allocations(void) { return allocations; }
uint32_t observed_export_fixture_frees(void) { return frees; }

char *fcb_observed_reader_export_range_cancelable(uint64_t handle, uint64_t start, uint64_t end,
    const char *destination, fcb_observed_reader_poll poll, void *context) {
    assert(handle == UINT64_C(0xfedcba9876543210));
    assert(start == UINT64_C(0x0020000100000047));
    assert(end == start + UINT64_C(0x100000000));
    assert(destination != NULL && strcmp(destination, "/exports/bytes-\xc3\xa9.bin") == 0);
    assert(poll != NULL && context != NULL && poll(context) == 0);
    ++calls;
    if (mode == 1 || mode == 5) {
        observed_export_fixture_cancel(context);
        assert(poll(context) != 0);
    }
    assert(strcmp(destination, "/exports/bytes-\xc3\xa9.bin") == 0);
    if (mode == 2 || mode == 5) { return NULL; }
    assert(owned == NULL);
    if (mode == 3) {
        owned = malloc(2); assert(owned != NULL); owned[0] = (char)255; owned[1] = 0;
    } else if (mode == 4) {
        size_t count = 256 * 1024 + 1;
        owned = malloc(count + 1); assert(owned != NULL);
        memset(owned, 'x', count); owned[count] = 0;
    } else {
        static const char reply[] = "{\"fixture\":\"export-effects-survive-cancel\"}";
        owned = malloc(sizeof(reply)); assert(owned != NULL); memcpy(owned, reply, sizeof(reply));
    }
    ++allocations;
    return owned;
}

void fcb_free_string(char *pointer) {
    assert(pointer != NULL && pointer == owned);
    ++frees; free(owned); owned = NULL;
}

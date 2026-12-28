#ifndef CHECK_H
#define CHECK_H

#include <stdio.h>

/* Says where something isn't as expected, and goes on with the next check. */
#define CHECK(expected) check((expected) != 0, #expected, __FILE__, __LINE__)

static int failures = 0;

static void check(int is_fine, const char *expected, const char *file, int line) {
    if (!is_fine) {
        failures++;
        printf("%s:%d: this isn't true: %s\n", file, line, expected);
    }
}

/* What main returns: 0 if everything was as expected. */
static int end_of_checks(void) {
    if (failures == 0) {
        printf("All tests passed.\n");
    }
    return failures == 0 ? 0 : 1;
}

#endif

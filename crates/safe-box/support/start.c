/* Linked into every program of the safe box. */
#include <stdio.h>
#include <unistd.h>

/* The C library doesn't show a question without a new line before the program
 * waits for the answer. Others do. */
__attribute__((constructor(101))) static void show_at_once(void) {
    if (isatty(STDOUT_FILENO)) setvbuf(stdout, NULL, _IONBF, 0);
}

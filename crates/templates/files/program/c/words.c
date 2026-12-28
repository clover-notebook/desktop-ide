#include "words.h"

#include <ctype.h>

size_t count_words(const char *text) {
    size_t count = 0;
    int is_in_word = 0;
    for (; *text != '\0'; text++) {
        int is_space = isspace((unsigned char)*text) != 0;
        if (!is_space && !is_in_word) {
            count++;
        }
        is_in_word = !is_space;
    }
    return count;
}

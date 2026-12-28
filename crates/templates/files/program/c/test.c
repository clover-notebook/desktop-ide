#include "../src/words.h"
#include "check.h"

int main(void) {
    CHECK(count_words("") == 0);
    CHECK(count_words("one") == 1);
    CHECK(count_words("  two\n\twords ") == 2);
    return end_of_checks();
}

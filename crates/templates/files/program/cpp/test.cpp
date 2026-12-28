#include "../src/words.hpp"
#include "check.h"

int main() {
    CHECK(count_words("") == 0);
    CHECK(count_words("one") == 1);
    CHECK(count_words("  two\n\twords ") == 2);
    return end_of_checks();
}

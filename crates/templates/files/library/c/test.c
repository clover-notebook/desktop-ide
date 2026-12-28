#include "@id@.h"
#include "check.h"

int main(void) {
    CHECK(@id@_limit(-5, 0, 10) == 0);
    CHECK(@id@_limit(5, 0, 10) == 5);
    CHECK(@id@_limit(15, 0, 10) == 10);
    return end_of_checks();
}

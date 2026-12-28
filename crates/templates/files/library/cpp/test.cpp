#include "@id@.hpp"
#include "check.h"

int main() {
    CHECK(@id@::limit(-5, 0, 10) == 0);
    CHECK(@id@::limit(5, 0, 10) == 5);
    CHECK(@id@::limit(15, 0, 10) == 10);
    return end_of_checks();
}

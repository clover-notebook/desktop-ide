#include "../src/tasks.hpp"
#include "check.h"

int main() {
    Tasks tasks;
    tasks.add("Write");
    tasks.add("Test");
    tasks.add("  ");
    CHECK(tasks.left() == 2);

    tasks.all()[0].is_done = true;
    CHECK(tasks.left() == 1);

    tasks.remove_done();
    CHECK(tasks.all().size() == 1);
    CHECK(tasks.all()[0].name == "Test");
    return end_of_checks();
}

#include <greatest.h>

static int is_leap_year(int year) { return (year % 4 == 0 && year % 100 != 0) || year % 400 == 0; }

TEST most_fourth_years_are_leap_years(void) {
    ASSERT(is_leap_year(2024));
    ASSERT_FALSE(is_leap_year(2025));
    PASS();
}

TEST centuries_are_special(void) {
    ASSERT_FALSE(is_leap_year(1900));
    ASSERT(is_leap_year(2000));
    PASS();
}

TEST four_centuries_have_97_of_them(void) {
    int count = 0;
    for (int year = 2001; year <= 2400; year++) count += is_leap_year(year);
    ASSERT_EQ_FMT(97, count, "%d");
    PASS();
}

SUITE(calendar) {
    RUN_TEST(most_fourth_years_are_leap_years);
    RUN_TEST(centuries_are_special);
    RUN_TEST(four_centuries_have_97_of_them);
}

GREATEST_MAIN_DEFS();

int main(int argc, char **argv) {
    GREATEST_MAIN_BEGIN();
    RUN_SUITE(calendar);
    GREATEST_MAIN_END();
}

#include <pcre2.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    PCRE2_SPTR pattern = (PCRE2_SPTR) "(?<year>\\d{4})-(?<month>\\d{2})-(?<day>\\d{2})";
    const char *text = "Moon: 1969-07-20, first web page: 1990-12-20, C23: 2024-10-31";

    int problem;
    PCRE2_SIZE place;
    pcre2_code *code = pcre2_compile(pattern, PCRE2_ZERO_TERMINATED, 0, &problem, &place, NULL);
    if (!code) {
        printf("The pattern is wrong at %zu\n", place);
        return 1;
    }
    pcre2_match_data *match = pcre2_match_data_create_from_pattern(code, NULL);

    PCRE2_SIZE start = 0;
    while (pcre2_match(code, (PCRE2_SPTR)text, strlen(text), start, 0, match, NULL) > 0) {
        PCRE2_SIZE *found = pcre2_get_ovector_pointer(match);
        PCRE2_UCHAR year[8], month[8];
        PCRE2_SIZE size = sizeof year;
        pcre2_substring_copy_byname(match, (PCRE2_SPTR) "year", year, &size);
        size = sizeof month;
        pcre2_substring_copy_byname(match, (PCRE2_SPTR) "month", month, &size);
        printf("%.*s: year %s, month %s\n", (int)(found[1] - found[0]), text + found[0], (char *)year, (char *)month);
        start = found[1];
    }
    pcre2_match_data_free(match);
    pcre2_code_free(code);
    return 0;
}

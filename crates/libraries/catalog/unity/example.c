#include <string.h>
#include "unity.h"

static void reverse(char *text) {
    for (size_t i = 0, j = strlen(text); i + 1 < j; i++) {
        char last = text[--j];
        text[j] = text[i];
        text[i] = last;
    }
}

// These run before and after every test.
void setUp(void) {}
void tearDown(void) {}

static void test_reverses_a_word(void) {
    char word[] = "clover";
    reverse(word);
    TEST_ASSERT_EQUAL_STRING("revolc", word);
}

static void test_keeps_an_empty_text(void) {
    char word[] = "";
    reverse(word);
    TEST_ASSERT_EQUAL_STRING("", word);
}

int main(void) {
    UNITY_BEGIN();
    RUN_TEST(test_reverses_a_word);
    RUN_TEST(test_keeps_an_empty_text);
    return UNITY_END();
}

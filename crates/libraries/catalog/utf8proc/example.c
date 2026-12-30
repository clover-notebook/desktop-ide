#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <utf8proc.h>

static void show(const char *what, const char *text, int options) {
    utf8proc_uint8_t *changed = NULL;
    utf8proc_ssize_t length = utf8proc_map((const utf8proc_uint8_t *)text, 0, &changed,
                                           (utf8proc_option_t)(options | UTF8PROC_NULLTERM | UTF8PROC_STABLE));
    if (length < 0) {
        printf("%s\n", utf8proc_errmsg(length));
        return;
    }
    printf("%-16s %s\n", what, (char *)changed);
    free(changed);
}

int main(void) {
    const char *text = "Ça va, Zoë? Straße";
    printf("%-16s %s\n", "Text", text);
    show("Without accents", text, UTF8PROC_DECOMPOSE | UTF8PROC_STRIPMARK);
    show("To compare", text, UTF8PROC_COMPOSE | UTF8PROC_CASEFOLD);

    int letters = 0;
    const utf8proc_uint8_t *at = (const utf8proc_uint8_t *)text;
    while (*at) {
        utf8proc_int32_t letter;
        at += utf8proc_iterate(at, -1, &letter);
        letters++;
    }
    printf("%d letters in %zu bytes\n", letters, strlen(text));
    return 0;
}

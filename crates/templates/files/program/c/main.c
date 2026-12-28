#include <stdio.h>

#include "words.h"

int main(int argc, char **argv) {
    const char *text = argc > 1 ? argv[1] : "Hello from @name@!";
    printf("%s\n", text);
    printf("Words: %lu\n", (unsigned long)count_words(text));
    return 0;
}

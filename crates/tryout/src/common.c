#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* One line of input has what one call gets, with a space after each value. A text is
   written as hexadecimal, after an `x`. A list begins with how many values it has. */
static char *clover_line, *clover_at, *clover_pieces[64];
static int clover_used;

static int clover_next(void) {
    static size_t room = 0;
    size_t length = 0;
    int letter;
    while ((letter = getchar()) != EOF && letter != '\n') {
        if (length + 2 > room) {
            room = room ? room * 2 : 4096;
            clover_line = (char *)realloc(clover_line, room);
            if (!clover_line)
                exit(1);
        }
        clover_line[length++] = (char)letter;
    }
    if (letter == EOF)
        return 0;
    if (!clover_line)
        clover_line = (char *)calloc(1, room = 4096);
    clover_line[length] = 0;
    clover_at = clover_line;
    return 1;
}

static char *clover_word(void) {
    char *start = clover_at;
    while (*clover_at && *clover_at != ' ')
        clover_at++;
    if (*clover_at)
        *clover_at++ = 0;
    return start;
}

struct clover_number {
    int kind;
    long long small;
    unsigned long long large;
    double real;
};

static struct clover_number clover_read(void) {
    const char *word = clover_word();
    struct clover_number number = {0, 0, 0, 0};
    if (strpbrk(word, ".enaif")) {
        number.kind = 2;
        number.real = strtod(word, NULL);
    } else if (*word == '-') {
        number.small = strtoll(word, NULL, 10);
    } else {
        number.kind = 1;
        number.large = strtoull(word, NULL, 10);
    }
    return number;
}

static struct clover_number clover_now;
#define CLOVER_NUMBER(T)                                                                       \
    (clover_now = clover_read(), clover_now.kind == 2   ? (T)clover_now.real                   \
                                 : clover_now.kind == 1 ? (T)clover_now.large                  \
                                                        : (T)clover_now.small)

static void *clover_room(size_t size) {
    void *room = calloc(1, size);
    if (!room || clover_used == 64)
        exit(1);
    return clover_pieces[clover_used++] = (char *)room;
}

static char *clover_text(void) {
    const char *word = clover_word() + 1;
    size_t length = strlen(word) / 2;
    char *text = (char *)clover_room(length + 4096);
    for (size_t i = 0; i < length; i++) {
        char pair[3] = {word[2 * i], word[2 * i + 1], 0};
        text[i] = (char)strtol(pair, NULL, 16);
    }
    return text;
}

static size_t clover_begin_list(void) { return (size_t)strtoull(clover_word(), NULL, 10); }

static void clover_fill_text(char *place, size_t size) {
    const char *text = clover_text();
    size_t i = 0;
    for (; i + 1 < size && text[i]; i++)
        place[i] = text[i];
    if (size)
        place[i] = 0;
}

/* For something that the function frees itself. */
static void *clover_given(size_t size) {
    void *room = calloc(1, size);
    if (!room)
        exit(1);
    return room;
}

/* Between the first two signs is what the function gets, then what it prints itself, and
   between the last two its answer. After each value comes a space. */
static void clover_sign(void) { putchar(30); }

static void clover_end_answer(void) {
    clover_sign();
    putchar('\n');
    fflush(stdout);
    while (clover_used)
        free(clover_pieces[--clover_used]);
}

static void clover_put(const char *words) { fputs(words, stdout); }

static void clover_put_letters(const char *text, size_t most) {
    for (size_t i = 0; text && i < most && text[i]; i++)
        printf("%02x", (unsigned char)text[i]);
    putchar(' ');
}

static void clover_put_text(int kind, const char *text) {
    putchar(kind);
    /* One without an end would never stop. */
    clover_put_letters(text, 10000);
}

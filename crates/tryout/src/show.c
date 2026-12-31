static void clover_show_real(double value) { printf("r%.17g", value); }
static void clover_show_small(long long value) { printf("i%lld", value); }
static void clover_show_large(unsigned long long value) { printf("i%llu", value); }
static void clover_show_truth(int value) { printf("b%d", value); }
static void clover_show_letter(int value) { printf("c%d", value); }
static void clover_show_text(const char *value) {
    if (value)
        clover_put_text('t', value);
    else
        clover_put("0");
}

/* A structure can't be given to any of them, so the choice falls on a pointer to it. */
#define CLOVER_KIND(value)                                                                     \
    _Generic((value), float: 1, double: 1, long double: 1, signed char: 2, short: 2, int: 2,   \
        long: 2, long long: 2, unsigned char: 3, unsigned short: 3, unsigned: 3,               \
        unsigned long: 3, unsigned long long: 3, _Bool: 4, char: 5, char *: 6,                 \
        const char *: 6, default: 0)
#define CLOVER_AS(T, value) (*(T *)(void *)&(value))

static void clover_show(int kind, size_t size, const void *value) {
    union {
        float f;
        double d;
        long double l;
        signed char c;
        short s;
        int i;
        long long q;
        const char *t;
    } it;
    memset(&it, 0, sizeof it);
    if (kind)
        memcpy(&it, value, size);
    switch (kind) {
    case 1:
        clover_show_real(size == sizeof(float) ? it.f : size == sizeof(double) ? it.d : (double)it.l);
        break;
    case 2:
        clover_show_small(size == 1 ? it.c : size == 2 ? it.s : size == 4 ? it.i : it.q);
        break;
    case 3:
        clover_show_large((unsigned long long)it.q);
        break;
    case 4:
        clover_show_truth(it.c);
        break;
    case 5:
        clover_show_letter(it.c);
        break;
    case 6:
        clover_show_text(it.t);
        break;
    default:
        clover_put("?");
    }
}

#define CLOVER_SHOW(value) clover_show(CLOVER_KIND(value), sizeof(value), &(value))
#define CLOVER_ELEMENT(value)                                                                  \
    CLOVER_SHOW(value);                                                                        \
    putchar(' ')

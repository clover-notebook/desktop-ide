#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <zstd.h>

int main(void) {
    // A table of numbers, as programs often save them.
    size_t size = 200000, used = 0;
    char *text = malloc(size);
    if (!text) return 1;
    for (int i = 0; used + 40 < size; i++) used += (size_t)snprintf(text + used, size - used, "%d;%d;%d\n", i, i * i % 97, i / 3);

    size_t most = ZSTD_compressBound(used);
    char *small = malloc(most), *back = malloc(used);
    if (!small || !back) return 1;
    printf("%zu bytes\n", used);
    // From very fast to very small.
    int levels[] = {1, 9, 19};
    for (int i = 0; i < 3; i++) {
        size_t small_size = ZSTD_compress(small, most, text, used, levels[i]);
        if (ZSTD_isError(small_size)) {
            printf("%s\n", ZSTD_getErrorName(small_size));
            return 1;
        }
        size_t back_size = ZSTD_decompress(back, used, small, small_size);
        int is_same = back_size == used && memcmp(text, back, used) == 0;
        printf("Level %2d: %4.1f %% of the size, %s\n", levels[i], 100.0 * (double)small_size / (double)used,
               is_same ? "nothing lost" : "but broken");
    }
    free(back);
    free(small);
    free(text);
    return 0;
}

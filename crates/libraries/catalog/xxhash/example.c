#include <stdio.h>
#include <string.h>
#include <xxhash.h>

int main(void) {
    const char *texts[] = {"clover", "clover", "Clover", ""};
    for (int i = 0; i < 4; i++) {
        XXH64_hash_t hash = XXH3_64bits(texts[i], strlen(texts[i]));
        printf("%-8s %016llx\n", texts[i], (unsigned long long)hash);
    }

    // Large files are read in parts.
    XXH3_state_t *state = XXH3_createState();
    if (!state) return 1;
    XXH3_64bits_reset(state);
    XXH3_64bits_update(state, "clo", 3);
    XXH3_64bits_update(state, "ver", 3);
    printf("%-8s %016llx\n", "in parts", (unsigned long long)XXH3_64bits_digest(state));
    XXH3_freeState(state);
    return 0;
}

#include <hashmap.h>
#include <stdio.h>
#include <string.h>

typedef struct {
    const char *word;
    int count;
} Entry;

static uint64_t hash(const void *item, uint64_t seed0, uint64_t seed1) {
    const Entry *entry = item;
    return hashmap_xxhash3(entry->word, strlen(entry->word), seed0, seed1);
}

static int compare(const void *left, const void *right, void *data) {
    (void)data;
    return strcmp(((const Entry *)left)->word, ((const Entry *)right)->word);
}

int main(void) {
    const char *words[] = {"rain", "sun", "rain", "wind", "rain", "sun", "snow"};
    struct hashmap *counts = hashmap_new(sizeof(Entry), 0, 1, 2, hash, compare, NULL, NULL);

    for (int i = 0; i < 7; i++) {
        const Entry *known = hashmap_get(counts, &(Entry){.word = words[i]});
        hashmap_set(counts, &(Entry){words[i], known ? known->count + 1 : 1});
    }

    printf("%zu different words\n", hashmap_count(counts));
    const char *questions[] = {"rain", "sun", "fog"};
    for (int i = 0; i < 3; i++) {
        const Entry *found = hashmap_get(counts, &(Entry){.word = questions[i]});
        printf("%-4s  %d\n", questions[i], found ? found->count : 0);
    }
    hashmap_free(counts);
    return 0;
}

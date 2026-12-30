#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <uthash.h>

typedef struct {
    char word[16];
    int count;
    UT_hash_handle hh; // makes it a part of a table
} Entry;

static int by_count(Entry *a, Entry *b) { return b->count - a->count; }

int main(void) {
    char text[] = "the cat and the dog and the bird";
    Entry *table = NULL;

    for (char *word = strtok(text, " "); word; word = strtok(NULL, " ")) {
        Entry *entry;
        HASH_FIND_STR(table, word, entry);
        if (!entry) {
            entry = calloc(1, sizeof *entry);
            if (!entry) return 1;
            snprintf(entry->word, sizeof entry->word, "%s", word);
            HASH_ADD_STR(table, word, entry);
        }
        entry->count++;
    }

    HASH_SORT(table, by_count);
    printf("%u different words\n", HASH_COUNT(table));
    Entry *entry, *next;
    HASH_ITER(hh, table, entry, next) {
        printf("%-5s %d\n", entry->word, entry->count);
        HASH_DEL(table, entry);
        free(entry);
    }
    return 0;
}

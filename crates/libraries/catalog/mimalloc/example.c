#include <mimalloc.h>
#include <stdio.h>
#include <time.h>

typedef struct Node {
    struct Node *next;
    int value;
} Node;

int main(void) {
    clock_t start = clock();
    // A heap of its own: all of it goes at once, without a loop.
    mi_heap_t *heap = mi_heap_new();
    Node *list = NULL;
    for (int i = 1; i <= 1000000; i++) {
        Node *node = mi_heap_malloc_tp(Node, heap);
        *node = (Node){list, i};
        list = node;
    }
    long long sum = 0;
    for (Node *node = list; node; node = node->next)
        sum += node->value;
    mi_heap_destroy(heap);

    printf("The sum of a million pieces of memory is %lld\n", sum);
    fprintf(stderr, "It took %.0f ms\n", (double)(clock() - start) * 1000 / CLOCKS_PER_SEC);

    // One by one, as with malloc.
    char *text = mi_strdup("Hello from mimalloc");
    printf("%s, with room for %zu letters\n", text, mi_usable_size(text) - 1);
    mi_free(text);
}

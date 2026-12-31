#include <sds.h>
#include <stdio.h>

int main(void) {
    // Each function gives the text back, because it may have moved to grow.
    sds list = sdsnew("Shopping:");
    const char *things[] = {"milk", "bread", "twelve eggs"};
    for (int i = 0; i < 3; i++) list = sdscatprintf(list, " %d) %s", i + 1, things[i]);
    printf("%s\n%zu letters\n\n", list, sdslen(list));
    sdsfree(list);

    sds line = sdsnew("  red, green, blue  ");
    line = sdstrim(line, " ");
    int count;
    sds *colors = sdssplitlen(line, (ssize_t)sdslen(line), ", ", 2, &count);
    for (int i = 0; i < count; i++) {
        sdstoupper(colors[i]);
        printf("%d. %s\n", i + 1, colors[i]);
    }
    sds joined = sdsjoinsds(colors, count, " + ", 3);
    puts(joined);

    sdsfree(joined);
    sdsfreesplitres(colors, count);
    sdsfree(line);
    return 0;
}

#include <stdio.h>
#include <string.h>
#include "zlib.h"

int main(void) {
    char text[2001] = "";
    while (strlen(text) + 7 < sizeof text) strcat(text, "clover ");

    unsigned char small[2100];
    uLongf small_size = sizeof small;
    if (compress(small, &small_size, (const Bytef *)text, strlen(text) + 1) != Z_OK) return 1;
    printf("%d bytes became %d\n", (int)strlen(text) + 1, (int)small_size);

    char back[sizeof text];
    uLongf back_size = sizeof back;
    if (uncompress((Bytef *)back, &back_size, small, small_size) != Z_OK) return 1;
    puts(strcmp(text, back) == 0 ? "And back again without a difference" : "Something is wrong");
    return 0;
}

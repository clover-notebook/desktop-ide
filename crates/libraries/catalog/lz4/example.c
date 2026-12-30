#include <lz4.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    char text[2000] = "";
    for (int i = 0; i < 40; i++) strcat(text, "Rain, rain, go away, come again another day. ");
    int size = (int)strlen(text) + 1;

    char small[LZ4_COMPRESSBOUND(sizeof text)];
    int small_size = LZ4_compress_default(text, small, size, sizeof small);
    printf("%d bytes became %d\n", size, small_size);

    char back[sizeof text];
    int back_size = LZ4_decompress_safe(small, back, small_size, sizeof back);
    printf("%d bytes came back, %s\n", back_size, strcmp(text, back) == 0 ? "all the same" : "but not the same");
    return 0;
}

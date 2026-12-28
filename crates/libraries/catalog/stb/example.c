#include <stdio.h>
#include "stb_ds.h"
#include "stb_image.h"
#include "stb_image_write.h"

#define SIZE 256

int main(void) {
    // Draws a picture and saves it beside the program.
    static unsigned char pixels[SIZE][SIZE][3];
    for (int y = 0; y < SIZE; y++) {
        for (int x = 0; x < SIZE; x++) {
            pixels[y][x][0] = (unsigned char)x;
            pixels[y][x][1] = (unsigned char)y;
            pixels[y][x][2] = (unsigned char)(x ^ y);
        }
    }
    if (!stbi_write_png("pattern.png", SIZE, SIZE, 3, pixels, SIZE * 3)) return 1;

    int width, height, channels;
    unsigned char *loaded = stbi_load("pattern.png", &width, &height, &channels, 3);
    if (!loaded) return 1;
    printf("pattern.png has %d x %d pixels\n", width, height);
    stbi_image_free(loaded);

    // A list that grows, and a table that finds a value by its name
    int *squares = NULL;
    for (int i = 0; i < 5; i++) arrput(squares, i * i);
    printf("%d squares, the last is %d\n", (int)arrlen(squares), arrlast(squares));
    arrfree(squares);

    struct { char *key; int value; } *ages = NULL;
    shput(ages, "Ada", 36);
    shput(ages, "Grace", 85);
    printf("Ada is %d\n", shget(ages, "Ada"));
    shfree(ages);
    return 0;
}

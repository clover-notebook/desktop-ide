#include <stdio.h>
#include <string.h>
#include "png.h"

#define SIZE 128

int main(void) {
    static png_byte pixels[SIZE][SIZE][3];
    for (int y = 0; y < SIZE; y++) {
        for (int x = 0; x < SIZE; x++) {
            pixels[y][x][0] = 10;
            pixels[y][x][1] = (png_byte)(255 - y);
            pixels[y][x][2] = (png_byte)(2 * x);
        }
    }
    png_image picture;
    memset(&picture, 0, sizeof picture);
    picture.version = PNG_IMAGE_VERSION;
    picture.width = SIZE;
    picture.height = SIZE;
    picture.format = PNG_FORMAT_RGB;
    if (!png_image_write_to_file(&picture, "gradient.png", 0, pixels, 0, NULL)) {
        printf("It can't be saved: %s\n", picture.message);
        return 1;
    }

    memset(&picture, 0, sizeof picture);
    picture.version = PNG_IMAGE_VERSION;
    if (!png_image_begin_read_from_file(&picture, "gradient.png")) return 1;
    printf("gradient.png has %d x %d pixels\n", (int)picture.width, (int)picture.height);
    png_image_free(&picture);
    return 0;
}

#include <qoi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(void) {
    enum { WIDTH = 320, HEIGHT = 200 };
    static unsigned char pixels[HEIGHT][WIDTH][3];
    for (int y = 0; y < HEIGHT; y++)
        for (int x = 0; x < WIDTH; x++) {
            int sun = (x - 230) * (x - 230) + (y - 90) * (y - 90) < 45 * 45;
            pixels[y][x][0] = sun ? 255 : (unsigned char)(40 + y);
            pixels[y][x][1] = sun ? 214 : (unsigned char)(50 + y / 3);
            pixels[y][x][2] = sun ? 110 : 120;
        }

    qoi_desc picture = {.width = WIDTH, .height = HEIGHT, .channels = 3, .colorspace = QOI_SRGB};
    int size;
    void *file = qoi_encode(pixels, &picture, &size);
    if (!file) return 1;
    printf("A sunset of %d x %d pixels\n", WIDTH, HEIGHT);
    printf("%6zu bytes in memory\n%6d bytes as QOI\n", sizeof pixels, size);

    // qoi_write and qoi_read do the same with a file.
    qoi_desc found;
    void *again = qoi_decode(file, size, &found, 3);
    int is_same = again && memcmp(again, pixels, sizeof pixels) == 0;
    printf("Every color is %s.\n", is_same ? "still the same" : "different");
    free(again);
    free(file);
    return !is_same;
}

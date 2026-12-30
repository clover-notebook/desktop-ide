#include <nanosvg.h>
#include <nanosvgrast.h>
#include <stdio.h>
#include <stdlib.h>

int main(void) {
    // Reading changes the text, so it can't be a constant.
    char svg[] = "<svg width='24' height='24'>"
                 "<circle cx='12' cy='12' r='11' fill='#0ae2a2'/>"
                 "<circle cx='8' cy='9' r='2' fill='black'/>"
                 "<circle cx='16' cy='9' r='2' fill='black'/>"
                 "<path d='M6 14 Q12 21 18 14' stroke='black' stroke-width='2' fill='none'/>"
                 "</svg>";
    NSVGimage *image = nsvgParse(svg, "px", 96);
    int shapes = 0;
    for (NSVGshape *shape = image->shapes; shape; shape = shape->next) shapes++;
    printf("%.0f x %.0f with %d shapes\n", image->width, image->height, shapes);

    enum { WIDTH = 48, HEIGHT = 48 };
    unsigned char *pixels = malloc(WIDTH * HEIGHT * 4);
    NSVGrasterizer *painter = nsvgCreateRasterizer();
    nsvgRasterize(painter, image, 0, 0, 2, pixels, WIDTH, HEIGHT, WIDTH * 4);

    // Letters are higher than wide, so every second row is enough.
    for (int y = 0; y < HEIGHT; y += 2) {
        for (int x = 0; x < WIDTH; x++) {
            const unsigned char *pixel = &pixels[(y * WIDTH + x) * 4];
            putchar(pixel[3] < 128 ? ' ' : pixel[1] > 128 ? '.' : '#');
        }
        putchar('\n');
    }
    nsvgDeleteRasterizer(painter);
    nsvgDelete(image);
    free(pixels);
    return 0;
}

#include "picture.h"

#define WIDTH 360
#define HEIGHT 240

// Draws the Mandelbrot set. Each point counts how long it stays near the center.
int main(void) {
    static unsigned char pixels[HEIGHT][WIDTH][3];
    for (int row = 0; row < HEIGHT; row++) {
        for (int column = 0; column < WIDTH; column++) {
            double a = (column - 240) / 110.0, b = (row - 120) / 110.0;
            double x = 0, y = 0;
            int steps = 0;
            while (x * x + y * y < 4 && steps < 100) {
                double next = x * x - y * y + a;
                y = 2 * x * y + b;
                x = next;
                steps++;
            }
            double light = steps == 100 ? 0 : steps / 25.0;
            if (light > 1) light = 1;
            pixels[row][column][0] = (unsigned char)(255 * light * light);
            pixels[row][column][1] = (unsigned char)(230 * light);
            pixels[row][column][2] = (unsigned char)(60 + 120 * light);
        }
    }
    show_picture("Mandelbrot", &pixels[0][0][0], WIDTH, HEIGHT, 3);
    return 0;
}

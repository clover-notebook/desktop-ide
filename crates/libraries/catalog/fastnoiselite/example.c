// In one file of the program, this line brings the functions themselves.
#define FNL_IMPL
#include "FastNoiseLite.h"
#include <stdio.h>

int main(void) {
    fnl_state noise = fnlCreateState();
    noise.seed = 12;
    noise.noise_type = FNL_NOISE_OPENSIMPLEX2;
    noise.fractal_type = FNL_FRACTAL_FBM;
    noise.octaves = 4;
    noise.frequency = 0.035f;

    // From deep water to high mountains.
    const char heights[] = "~~~--..,,::ooOO##^^";
    const int most = sizeof heights - 2;
    for (int y = 0; y < 22; y++) {
        for (int x = 0; x < 76; x++) {
            float height = fnlGetNoise2D(&noise, (float)x, y * 2.0f) * 0.75f + 0.5f;
            int step = (int)(height * most);
            putchar(heights[step < 0 ? 0 : step > most ? most : step]);
        }
        putchar('\n');
    }
}

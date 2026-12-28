#include <math.h>
#include "sound.h"

#define RATE 44100

int main(void) {
    static float samples[RATE * 2];
    const double notes[] = {261.63, 329.63, 392.00, 523.25};
    // Four notes, each half a second and quieter toward its end
    for (int i = 0; i < RATE * 2; i++) {
        double t = i / (double)RATE;
        int note = (int)(t * 2);
        double since = t - note / 2.0;
        samples[i] = (float)(0.4 * sin(2 * 3.14159265 * notes[note] * t) * exp(-4 * since));
    }
    play_sound("Four notes", samples, RATE * 2, 1, RATE);
    return 0;
}

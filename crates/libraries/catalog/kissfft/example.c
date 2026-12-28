#include <math.h>
#include <stdio.h>
#include "kiss_fftr.h"
#include "plot.h"

#define PI 3.14159265358979
#define SIZE 1024
#define RATE 1024.0 // Samples per second

int main(void) {
    static float signal[SIZE];
    static kiss_fft_cpx tones[SIZE / 2 + 1];
    // Two tones that are hard to tell apart in the signal
    plot_chart("Signal", "seconds", NULL);
    for (int i = 0; i < SIZE; i++) {
        double t = i / RATE;
        signal[i] = (float)(sin(2 * PI * 50 * t) + 0.5 * sin(2 * PI * 120 * t));
        if (i < 200) plot("Signal", t, signal[i]);
    }

    kiss_fftr_cfg plan = kiss_fftr_alloc(SIZE, 0, NULL, NULL);
    kiss_fftr(plan, signal, tones);
    kiss_fftr_free(plan);

    plot_chart("Spectrum", "Hz", "strength");
    for (int i = 0; i < 200; i++) {
        double strength = 2 * hypot(tones[i].r, tones[i].i) / SIZE;
        plot("Strength", i * RATE / SIZE, strength);
        if (strength > 0.1) printf("%.0f Hz: %.2f\n", i * RATE / SIZE, strength);
    }
    return 0;
}

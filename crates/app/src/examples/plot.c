#include <math.h>
#include "plot.h"

int main(void) {
    plot_chart("Two waves", "seconds", "height");
    for (int i = 0; i <= 200; i++) {
        double t = i / 40.0;
        plot("Loud", t, sin(4 * t));
        plot("Quiet", t, 0.5 * sin(7 * t) * exp(-t / 3));
    }
    return 0;
}

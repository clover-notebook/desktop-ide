#include <stdio.h>
#include "stats.h"

int main(void) {
    const double times[] = {12.1, 11.8, 12.6, 13.0, 11.9};
    Stats laps = {0};
    for (int i = 0; i < 5; i++) stats_push(&laps, times[i]);
    printf("Mean: %.2f s\n", stats_mean(&laps));
    printf("Range: %.1f to %.1f s\n", laps.min, laps.max);
    printf("Standard deviation: %.2f s\n", stats_stddev(&laps));
    return 0;
}

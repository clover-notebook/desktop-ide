#include <stdio.h>
#include <stdlib.h>
#include "kann.h"
#include "plot.h"

#define POINTS 400

// Teaches a small neural network which points are inside a circle.
int main(void) {
    static float in[POINTS][2], out[POINTS][1];
    kann_srand(1);
    for (int i = 0; i < POINTS; i++) {
        float x = in[i][0] = 2 * kann_drand() - 1, y = in[i][1] = 2 * kann_drand() - 1;
        out[i][0] = x * x + y * y < 0.5f;
    }

    kad_node_t *layer = kann_layer_input(2);
    layer = kad_tanh(kann_layer_dense(layer, 16));
    layer = kad_tanh(kann_layer_dense(layer, 16));
    kann_t *net = kann_new(kann_layer_cost(layer, 1, KANN_C_CEB), 0);

    // Learns from 40 points at a time.
    kann_set_batch_size(net, 40);
    int size = kann_size_var(net);
    float *memory = calloc(size, sizeof(float));
    plot_chart("Learning", "round", "error");
    for (int round = 0; round < 300; round++) {
        float error = 0;
        for (int from = 0; from < POINTS; from += 40) {
            float *x = in[from], *y = out[from];
            kann_feed_bind(net, KANN_F_IN, 0, &x);
            kann_feed_bind(net, KANN_F_TRUTH, 0, &y);
            error += kann_cost(net, 0, 1) / (POINTS / 40);
            kann_RMSprop(size, 0.005f, NULL, 0.9f, net->g, net->x, memory);
        }
        plot("Error", round, error);
        if (round % 50 == 0) printf("Round %3d: error %.3f\n", round, error);
    }

    kann_set_batch_size(net, 1);
    float center[] = {0, 0}, corner[] = {1, 1};
    printf("Inside the circle? Center: %.2f", kann_apply1(net, center)[0]);
    printf(", corner: %.2f\n", kann_apply1(net, corner)[0]);
    free(memory);
    kann_delete(net);
    return 0;
}

// In one file of the program, this line brings the functions themselves.
#define CUTE_C2_IMPLEMENTATION
#include "cute_c2.h"
#include <stdio.h>

int main(void) {
    c2Circle ball = {{2, 3}, 2};
    c2AABB wall = {{30, 0}, {32, 12}};
    c2Capsule ramp = {{8, 11}, {22, 14}, 1};

    // The ball flies to the right and falls until something is in its way.
    c2v speed = {1.5f, 0.4f};
    for (int step = 1; step <= 40; step++) {
        ball.p = c2Add(ball.p, speed);
        speed.y += 0.12f;
        const char *what = NULL;
        c2Manifold touch = {0};
        c2CircletoAABBManifold(ball, wall, &touch);
        if (touch.count) what = "wall";
        if (!what) {
            c2CircletoCapsuleManifold(ball, ramp, &touch);
            if (touch.count) what = "ramp";
        }
        if (what) {
            printf("After %d steps it hits the %s at %.1f, %.1f\n", step, what, ball.p.x, ball.p.y);
            printf("It is %.2f deep. Push it along %.2f, %.2f\n", touch.depths[0], -touch.n.x, -touch.n.y);
            break;
        }
    }

    // A look along a line, as for a laser.
    c2Ray ray = {{0, 6}, {1, 0}, 100};
    c2Raycast hit;
    if (c2RaytoAABB(ray, wall, &hit)) printf("The laser reaches the wall after %.0f\n", hit.t);
}

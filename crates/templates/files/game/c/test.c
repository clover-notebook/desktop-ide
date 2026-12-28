#include "../src/ball.h"
#include "check.h"

int main(void) {
    Ball ball = {{50, 50}, {100, 0}, 10, {255, 255, 255, 255}};

    move_ball(&ball, 0.25f, 100, 100);
    CHECK(ball.place.x == 75);
    CHECK(ball.place.y == 50);

    /* The right side sends it back. */
    move_ball(&ball, 0.5f, 100, 100);
    CHECK(ball.place.x == 90);
    CHECK(ball.speed.x == -100);
    return end_of_checks();
}

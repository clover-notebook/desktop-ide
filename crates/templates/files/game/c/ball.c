#include "ball.h"

/* One direction at a time: the new place, and the speed after a bounce. */
static float move(float place, float *speed, float radius, float size, float seconds) {
    place += *speed * seconds;
    if (place < radius && *speed < 0) {
        *speed = -*speed;
        return radius;
    }
    if (place > size - radius && *speed > 0) {
        *speed = -*speed;
        return size - radius;
    }
    return place;
}

void move_ball(Ball *ball, float seconds, float width, float height) {
    ball->place.x = move(ball->place.x, &ball->speed.x, ball->radius, width, seconds);
    ball->place.y = move(ball->place.y, &ball->speed.y, ball->radius, height, seconds);
}

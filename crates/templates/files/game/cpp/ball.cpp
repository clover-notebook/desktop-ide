#include "ball.hpp"

// One direction at a time.
static void move_along(float& place, float& speed, float radius, float size, float seconds) {
    place += speed * seconds;
    if (place < radius && speed < 0) {
        speed = -speed;
        place = radius;
    } else if (place > size - radius && speed > 0) {
        speed = -speed;
        place = size - radius;
    }
}

void Ball::move(float seconds, float width, float height) {
    move_along(place.x, speed.x, radius, width, seconds);
    move_along(place.y, speed.y, radius, height, seconds);
}

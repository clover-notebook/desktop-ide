#pragma once

#include "raylib.h"

struct Ball {
    Vector2 place;
    Vector2 speed;  // pixels in a second
    float radius;
    Color color;

    // Moves it for some seconds. It bounces off the sides of a box.
    void move(float seconds, float width, float height);
};

#ifndef BALL_H
#define BALL_H

#include "raylib.h"

typedef struct Ball {
    Vector2 place;
    Vector2 speed; /* pixels in a second */
    float radius;
    Color color;
} Ball;

/* Moves a ball for some seconds. It bounces off the sides of a box. */
void move_ball(Ball *ball, float seconds, float width, float height);

#endif

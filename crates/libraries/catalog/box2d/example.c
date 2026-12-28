#include <stdio.h>
#include "box2d/box2d.h"

int main(void) {
    b2WorldDef world_def = b2DefaultWorldDef();
    world_def.gravity = (b2Vec2){0, -10};
    b2WorldId world = b2CreateWorld(&world_def);

    b2BodyDef ground_def = b2DefaultBodyDef();
    ground_def.position.y = -1;
    b2BodyId ground = b2CreateBody(world, &ground_def);
    b2ShapeDef ground_shape = b2DefaultShapeDef();
    b2Polygon ground_box = b2MakeBox(50, 1);
    b2CreatePolygonShape(ground, &ground_shape, &ground_box);

    b2BodyDef ball_def = b2DefaultBodyDef();
    ball_def.type = b2_dynamicBody;
    ball_def.position.y = 10;
    b2BodyId ball = b2CreateBody(world, &ball_def);
    b2ShapeDef ball_shape = b2DefaultShapeDef();
    ball_shape.density = 1;
    ball_shape.material.restitution = 0.7f;
    b2Circle circle = {{0, 0}, 0.5f};
    b2CreateCircleShape(ball, &ball_shape, &circle);

    // A falling ball that bounces, 60 steps for each second
    for (int step = 0; step < 240; step++) {
        b2World_Step(world, 1.0f / 60, 4);
        if (step % 6 == 0) printf("%*s\n", 1 + (int)(b2Body_GetPosition(ball).y * 6), "o");
    }
    b2DestroyWorld(world);
    return 0;
}

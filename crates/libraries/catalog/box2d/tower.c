#include "box2d/box2d.h"
#include "raylib.h"

#define BOXES 78
#define METER 30.f

// Box2D moves the boxes and raylib draws them. Click to throw a ball.
int main(void) {
    SetConfigFlags(FLAG_MSAA_4X_HINT | FLAG_VSYNC_HINT);
    InitWindow(960, 600, "A tower to knock over");
    SetTargetFPS(60);
    b2WorldDef world_def = b2DefaultWorldDef();
    world_def.gravity = (b2Vec2){0, -10};
    b2WorldId world = b2CreateWorld(&world_def);
    b2ShapeDef shape = b2DefaultShapeDef();

    b2BodyDef ground_def = b2DefaultBodyDef();
    b2BodyId ground = b2CreateBody(world, &ground_def);
    b2Polygon floor = b2MakeOffsetBox(60, 1, (b2Vec2){0, -1}, b2MakeRot(0));
    b2CreatePolygonShape(ground, &shape, &floor);

    b2BodyDef body = b2DefaultBodyDef();
    body.type = b2_dynamicBody;
    b2BodyId boxes[BOXES];
    b2Polygon square = b2MakeBox(0.5f, 0.5f);
    for (int row = 0, next = 0; row < 12; row++) {
        for (int place = 0; place < 12 - row; place++, next++) {
            body.position = (b2Vec2){3 + place * 1.05f + row * 0.525f, 0.5f + row};
            boxes[next] = b2CreateBody(world, &body);
            b2CreatePolygonShape(boxes[next], &shape, &square);
        }
    }

    b2Circle circle = {{0, 0}, 0.9f};
    body.position = (b2Vec2){-14, 5};
    body.linearVelocity = (b2Vec2){26, 3};
    b2BodyId ball = b2CreateBody(world, &body);
    shape.density = 6;
    b2CreateCircleShape(ball, &shape, &circle);

    while (!WindowShouldClose()) {
        if (IsMouseButtonPressed(MOUSE_BUTTON_LEFT)) {
            b2Body_SetTransform(ball, (b2Vec2){-14, 5}, b2MakeRot(0));
            b2Body_SetLinearVelocity(ball, (b2Vec2){26, (560 - GetMousePosition().y) / 60});
        }
        b2World_Step(world, 1 / 60.f, 4);

        BeginDrawing();
        ClearBackground((Color){244, 246, 248, 255});
        DrawRectangle(0, 560, 960, 40, (Color){52, 62, 76, 255});
        for (int i = 0; i < BOXES; i++) {
            b2Vec2 place = b2Body_GetPosition(boxes[i]);
            float angle = b2Rot_GetAngle(b2Body_GetRotation(boxes[i])) * -RAD2DEG;
            Rectangle box = {480 + place.x * METER, 560 - place.y * METER, METER, METER};
            DrawRectanglePro(box, (Vector2){METER / 2, METER / 2}, angle, ColorFromHSV(20 + i * 0.5f, 0.7f, 0.95f));
            box.width = box.height = METER - 5;
            DrawRectanglePro(box, (Vector2){METER / 2 - 2.5f, METER / 2 - 2.5f}, angle, ColorFromHSV(28 + i * 0.5f, 0.5f, 1));
        }
        b2Vec2 place = b2Body_GetPosition(ball);
        DrawCircleV((Vector2){480 + place.x * METER, 560 - place.y * METER}, 0.9f * METER, (Color){0, 131, 93, 255});
        EndDrawing();
    }
    b2DestroyWorld(world);
    CloseWindow();
    return 0;
}

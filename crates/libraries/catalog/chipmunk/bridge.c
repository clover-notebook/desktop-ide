#include <chipmunk/chipmunk.h>
#include <raylib.h>

// Boxes and balls fall onto a bridge of planks that hang on each other.

enum { PLANKS = 18, THINGS = 40 };

static cpBody *add(cpSpace *space, float x, float y, float width, float height, float radius) {
    float mass = width * height / 900;
    float moment = radius > 0 ? cpMomentForCircle(mass, 0, radius, cpvzero) : cpMomentForBox(mass, width, height);
    cpBody *body = cpSpaceAddBody(space, cpBodyNew(mass, moment));
    cpBodySetPosition(body, cpv(x, y));
    cpShape *shape = radius > 0 ? cpCircleShapeNew(body, radius, cpvzero) : cpBoxShapeNew(body, width, height, 1);
    cpShapeSetFriction(shape, 0.8);
    cpShapeSetElasticity(shape, 0.2);
    cpSpaceAddShape(space, shape);
    return body;
}

int main(void) {
    SetConfigFlags(FLAG_MSAA_4X_HINT);
    InitWindow(960, 600, "A bridge");
    SetTargetFPS(60);
    cpSpace *space = cpSpaceNew();
    cpSpaceSetIterations(space, 40);
    cpSpaceSetGravity(space, cpv(0, 600));

    // Each plank hangs on the one before, and both ends on the ground.
    cpBody *ground = cpSpaceGetStaticBody(space), *planks[PLANKS], *before = ground;
    for (int i = 0; i < PLANKS; i++) {
        float x = 165 + 37.0f * i;
        planks[i] = add(space, x, 330, 34, 14, 0);
        cpSpaceAddConstraint(space, cpPivotJointNew(before, planks[i], cpv(x - 18.5, 330)));
        before = planks[i];
    }
    cpSpaceAddConstraint(space, cpPivotJointNew(before, ground, cpv(165 + 37.0 * PLANKS - 18.5, 330)));

    Color colors[] = {{10, 226, 162, 255}, {255, 203, 92, 255}, {104, 172, 255, 255}, {255, 122, 122, 255}};
    cpBody *things[THINGS];
    float sizes[THINGS];
    int count = 0, frame = 0;

    while (!WindowShouldClose()) {
        if (frame++ % 12 == 0 && count < THINGS) {
            sizes[count] = (float)GetRandomValue(22, 44);
            float radius = count % 2 ? sizes[count] / 2 : 0;
            things[count] = add(space, (float)GetRandomValue(260, 700), -40, sizes[count], sizes[count], radius);
            count++;
        }
        cpSpaceStep(space, 1 / 60.0);

        BeginDrawing();
        ClearBackground((Color){24, 28, 34, 255});
        DrawRectangle(0, 322, 146, 278, (Color){52, 60, 70, 255});
        DrawRectangle(814, 322, 146, 278, (Color){52, 60, 70, 255});
        for (int i = 0; i < PLANKS; i++) {
            cpVect at = cpBodyGetPosition(planks[i]);
            DrawRectanglePro((Rectangle){at.x, at.y, 34, 14}, (Vector2){17, 7}, cpBodyGetAngle(planks[i]) * RAD2DEG,
                             (Color){176, 124, 82, 255});
        }
        for (int i = 0; i < count; i++) {
            cpVect at = cpBodyGetPosition(things[i]);
            float half = sizes[i] / 2, angle = cpBodyGetAngle(things[i]);
            if (i % 2) {
                DrawCircleV((Vector2){at.x, at.y}, half, colors[i % 4]);
                DrawLineEx((Vector2){at.x, at.y}, (Vector2){at.x + half * cosf(angle), at.y + half * sinf(angle)}, 2,
                           (Color){24, 28, 34, 255});
            } else {
                DrawRectanglePro((Rectangle){at.x, at.y, sizes[i], sizes[i]}, (Vector2){half, half}, angle * RAD2DEG,
                                 colors[i % 4]);
            }
        }
        EndDrawing();
    }
    cpSpaceFree(space);
    CloseWindow();
    return 0;
}

#include <math.h>
#include "raylib.h"

// A sea of blocks in 3D. Move the mouse wheel to come closer.
int main(void) {
    SetConfigFlags(FLAG_MSAA_4X_HINT | FLAG_VSYNC_HINT);
    InitWindow(960, 600, "A sea of blocks");
    Camera3D camera = {{0}, {0, 0, 0}, {0, 1, 0}, 45, CAMERA_PERSPECTIVE};
    float distance = 20;

    while (!WindowShouldClose()) {
        float time = (float)GetTime();
        distance -= GetMouseWheelMove();
        if (distance < 8) distance = 8;
        camera.position = (Vector3){sinf(time / 5) * distance, distance * 0.6f, cosf(time / 5) * distance};

        BeginDrawing();
        ClearBackground((Color){16, 20, 26, 255});
        BeginMode3D(camera);
        for (int x = -8; x <= 8; x++) {
            for (int z = -8; z <= 8; z++) {
                float wave = sinf(sqrtf((float)(x * x + z * z)) - time * 2);
                float height = 1.6f + wave;
                Vector3 place = {(float)x, height / 2, (float)z};
                DrawCube(place, 0.86f, height, 0.86f, ColorFromHSV(165 + wave * 45, 0.75f, 0.65f + wave * 0.3f));
                DrawCubeWires(place, 0.86f, height, 0.86f, (Color){16, 20, 26, 160});
            }
        }
        EndMode3D();
        DrawText("raylib", 28, 26, 30, RAYWHITE);
        EndDrawing();
    }
    CloseWindow();
    return 0;
}

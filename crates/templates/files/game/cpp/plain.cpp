#include "raylib.h"

int main() {
    SetConfigFlags(FLAG_MSAA_4X_HINT | FLAG_VSYNC_HINT | FLAG_WINDOW_RESIZABLE);
    InitWindow(960, 600, "@name@");

    while (!WindowShouldClose()) {
        BeginDrawing();
        ClearBackground({24, 28, 34, 255});
        DrawText("Hello!", 24, 24, 20, LIGHTGRAY);
        EndDrawing();
    }
    CloseWindow();
}

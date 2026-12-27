#include "raylib.h"

int main(void) {
    SetConfigFlags(FLAG_MSAA_4X_HINT | FLAG_VSYNC_HINT);
    InitWindow(800, 450, "raylib");
    Vector2 ball = {400, 225};
    Vector2 speed = {260, 190};
    float radius = 26;

    while (!WindowShouldClose()) {
        float time = GetFrameTime();
        ball.x += speed.x * time;
        ball.y += speed.y * time;
        if ((ball.x < radius && speed.x < 0) || (ball.x > GetScreenWidth() - radius && speed.x > 0)) speed.x = -speed.x;
        if ((ball.y < radius && speed.y < 0) || (ball.y > GetScreenHeight() - radius && speed.y > 0)) speed.y = -speed.y;
        if (IsMouseButtonDown(MOUSE_BUTTON_LEFT)) ball = GetMousePosition();

        BeginDrawing();
        ClearBackground((Color){24, 28, 34, 255});
        DrawText("Hold the mouse button to catch the ball", 24, 24, 20, LIGHTGRAY);
        DrawCircleV(ball, radius, (Color){10, 226, 162, 255});
        DrawFPS(24, 410);
        EndDrawing();
    }
    CloseWindow();
    return 0;
}

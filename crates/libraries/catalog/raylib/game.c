#include "raylib.h"

#define COLUMNS 12
#define ROWS 6

// A whole small game: hit every brick. Move with the mouse or the arrow keys.
int main(void) {
    SetConfigFlags(FLAG_MSAA_4X_HINT | FLAG_VSYNC_HINT);
    InitWindow(960, 600, "Bricks");
    bool is_gone[ROWS][COLUMNS] = {0};
    Rectangle paddle = {410, 556, 140, 14};
    Vector2 ball = {480, 400}, speed = {250, -330};
    int points = 0;

    while (!WindowShouldClose()) {
        float time = GetFrameTime();
        if (GetMouseDelta().x != 0) paddle.x = GetMousePosition().x - paddle.width / 2;
        if (IsKeyDown(KEY_LEFT)) paddle.x -= 620 * time;
        if (IsKeyDown(KEY_RIGHT)) paddle.x += 620 * time;

        ball.x += speed.x * time;
        ball.y += speed.y * time;
        if ((ball.x < 10 && speed.x < 0) || (ball.x > 950 && speed.x > 0)) speed.x = -speed.x;
        if (ball.y < 10 && speed.y < 0) speed.y = -speed.y;
        if (speed.y > 0 && CheckCollisionCircleRec(ball, 10, paddle)) {
            speed.y = -speed.y;
            // The place on the paddle decides where the ball goes.
            speed.x = (ball.x - paddle.x - paddle.width / 2) * 6;
        }
        if (ball.y > 640) {
            ball = (Vector2){480, 400};
            speed = (Vector2){250, -330};
        }

        BeginDrawing();
        ClearBackground((Color){18, 20, 30, 255});
        for (int row = 0; row < ROWS; row++) {
            for (int column = 0; column < COLUMNS; column++) {
                if (is_gone[row][column]) continue;
                Rectangle brick = {30 + column * 75.f, 80 + row * 34.f, 69, 28};
                if (CheckCollisionCircleRec(ball, 10, brick)) {
                    is_gone[row][column] = true;
                    speed.y = -speed.y;
                    points += 10;
                }
                DrawRectangleRounded(brick, 0.3f, 6, ColorFromHSV(row * 38.f + 340, 0.6f, 0.95f));
            }
        }
        DrawRectangleRounded(paddle, 1, 8, RAYWHITE);
        DrawCircleV(ball, 10, (Color){10, 226, 162, 255});
        DrawText(TextFormat("%i points", points), 30, 28, 26, LIGHTGRAY);
        EndDrawing();
    }
    CloseWindow();
    return 0;
}

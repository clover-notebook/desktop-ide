#include "ball.h"

#define MOST_BALLS 500

static Ball new_ball(Vector2 place) {
    Ball ball;
    ball.place = place;
    ball.speed.x = (float)GetRandomValue(-240, 240);
    ball.speed.y = (float)GetRandomValue(-240, 240);
    ball.radius = (float)GetRandomValue(5, 18);
    ball.color = ColorFromHSV((float)GetRandomValue(120, 190), 0.8f, 0.9f);
    return ball;
}

int main(void) {
    static Ball balls[MOST_BALLS];
    int count = 0;

    SetConfigFlags(FLAG_MSAA_4X_HINT | FLAG_VSYNC_HINT | FLAG_WINDOW_RESIZABLE);
    InitWindow(960, 600, "@name@");
    while (count < 40) {
        balls[count++] = new_ball((Vector2){480, 300});
    }

    while (!WindowShouldClose()) {
        if (IsMouseButtonDown(MOUSE_BUTTON_LEFT) && count < MOST_BALLS) {
            balls[count++] = new_ball(GetMousePosition());
        }
        for (int i = 0; i < count; i++) {
            move_ball(&balls[i], GetFrameTime(), (float)GetScreenWidth(), (float)GetScreenHeight());
        }

        BeginDrawing();
        ClearBackground((Color){24, 28, 34, 255});
        for (int i = 0; i < count; i++) {
            DrawCircleV(balls[i].place, balls[i].radius, balls[i].color);
        }
        DrawText("Hold the mouse button for more", 24, 24, 20, LIGHTGRAY);
        EndDrawing();
    }
    CloseWindow();
    return 0;
}

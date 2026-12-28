#include <vector>

#include "ball.hpp"

static float random_between(int lowest, int highest) {
    return static_cast<float>(GetRandomValue(lowest, highest));
}

static Ball new_ball(Vector2 place) {
    Vector2 speed{random_between(-240, 240), random_between(-240, 240)};
    Color color = ColorFromHSV(random_between(120, 190), 0.8f, 0.9f);
    return {place, speed, random_between(5, 18), color};
}

int main() {
    SetConfigFlags(FLAG_MSAA_4X_HINT | FLAG_VSYNC_HINT | FLAG_WINDOW_RESIZABLE);
    InitWindow(960, 600, "@name@");
    std::vector<Ball> balls;
    for (int i = 0; i < 40; i++) {
        balls.push_back(new_ball({480, 300}));
    }

    while (!WindowShouldClose()) {
        if (IsMouseButtonDown(MOUSE_BUTTON_LEFT)) {
            balls.push_back(new_ball(GetMousePosition()));
        }
        auto width = static_cast<float>(GetScreenWidth());
        auto height = static_cast<float>(GetScreenHeight());
        for (Ball& ball : balls) {
            ball.move(GetFrameTime(), width, height);
        }

        BeginDrawing();
        ClearBackground({24, 28, 34, 255});
        for (const Ball& ball : balls) {
            DrawCircleV(ball.place, ball.radius, ball.color);
        }
        DrawText("Hold the mouse button for more", 24, 24, 20, LIGHTGRAY);
        EndDrawing();
    }
    CloseWindow();
}

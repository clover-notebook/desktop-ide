#include <raylib-cpp.hpp>

#include <vector>

struct Ball {
    raylib::Vector2 place;
    raylib::Vector2 speed;
    raylib::Color color;
};

int main() {
    raylib::Window window(960, 600, "raylib-cpp", FLAG_MSAA_4X_HINT);
    window.SetTargetFPS(60);

    std::vector<Ball> balls;
    for (int i = 0; i < 24; i++) {
        balls.push_back({{40.0f + 38 * i, 60.0f + 9 * i}, {2.0f + i % 5, 0},
                         raylib::Color(raylib::Vector3(i * 15.0f, 0.55f, 0.9f))});
    }

    while (!window.ShouldClose()) {
        for (Ball& ball : balls) {
            // Vectors add and multiply like numbers.
            ball.speed += raylib::Vector2(0, 0.25f);
            ball.place += ball.speed;
            if (ball.place.y > 560) ball.speed.y = -ball.speed.y * 0.98f, ball.place.y = 560;
            if (ball.place.x < 24 || ball.place.x > 936) ball.speed.x = -ball.speed.x;
        }

        window.BeginDrawing();
        window.ClearBackground(raylib::Color(24, 32, 38));
        for (const Ball& ball : balls) ball.place.DrawCircle(24, ball.color);
        raylib::DrawText("The window closes itself at the end", 24, 24, 24, RAYWHITE);
        window.EndDrawing();
    }
}

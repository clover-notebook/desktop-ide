#include <cmath>
#include <cstdlib>
#include <delaunator.hpp>
#include <raylib.h>
#include <vector>

// Points that wander around, and the triangles between them. Each frame connects them again.

constexpr int width = 960, height = 600;

struct Point {
    float x, y, turn, speed;
};

int main() {
    SetConfigFlags(FLAG_MSAA_4X_HINT);
    InitWindow(width, height, "Move the mouse");
    SetTargetFPS(60);

    std::vector<Point> points;
    for (int y = 0; y <= 8; y++)
        for (int x = 0; x <= 12; x++) {
            float left = x * 90.0f - 60, top = y * 90.0f - 60;
            points.push_back({left + GetRandomValue(-34, 34), top + GetRandomValue(-34, 34),
                              GetRandomValue(0, 628) / 100.0f, GetRandomValue(30, 90) / 100.0f});
        }

    while (!WindowShouldClose()) {
        float time = (float)GetTime();
        std::vector<double> places;
        for (const Point &point : points) {
            places.push_back(point.x + 22 * std::cos(time * point.speed + point.turn));
            places.push_back(point.y + 22 * std::sin(time * point.speed + point.turn));
        }
        Vector2 mouse = GetMousePosition();
        places.push_back(mouse.x + 0.5);
        places.push_back(mouse.y + 0.5);
        delaunator::Delaunator net(places);

        BeginDrawing();
        ClearBackground(BLACK);
        for (std::size_t i = 0; i < net.triangles.size(); i += 3) {
            Vector2 corners[3];
            for (int j = 0; j < 3; j++) {
                std::size_t place = net.triangles[i + j];
                corners[j] = {(float)places[2 * place], (float)places[2 * place + 1]};
            }
            Vector2 middle = {(corners[0].x + corners[1].x + corners[2].x) / 3,
                              (corners[0].y + corners[1].y + corners[2].y) / 3};
            // The side that a triangle turns to the light decides how bright it is.
            float light = std::sin(middle.x * 0.021f + corners[0].y * 0.013f) * 12;
            float near = std::fmax(0.0f, 1 - std::hypot(middle.x - mouse.x, middle.y - mouse.y) / 220) * 55;
            Color color = ColorFromHSV(205 + middle.y / height * 150, 0.62f, 1);
            float strength = (0.45f + (light + near) / 100 + middle.y / height * 0.3f);
            color = ColorBrightness(color, std::fmin(0.4f, strength - 0.85f));
            DrawTriangle(corners[0], corners[1], corners[2], color);
            DrawTriangle(corners[0], corners[2], corners[1], color);
            DrawTriangleLines(corners[0], corners[1], corners[2], Fade(BLACK, 0.16f));
        }
        EndDrawing();
    }
    CloseWindow();
}

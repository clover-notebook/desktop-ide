#include <entt/entt.hpp>
#include <iostream>

struct Position { float x, y; };
struct Speed { float x, y; };

int main() {
    entt::registry registry;
    for (int i = 0; i < 5; i++) {
        const auto thing = registry.create();
        registry.emplace<Position>(thing, i * 10.0f, 0.0f);
        if (i % 2 == 0) registry.emplace<Speed>(thing, 1.0f, i * 0.5f);
    }

    // Only the things that have both parts move.
    for (int step = 0; step < 10; step++)
        for (auto [thing, position, speed] : registry.view<Position, Speed>().each()) {
            position.x += speed.x;
            position.y += speed.y;
        }

    for (auto [thing, position] : registry.view<Position>().each())
        std::cout << "Thing " << entt::to_integral(thing) << " is at " << position.x << ", " << position.y << '\n';
}

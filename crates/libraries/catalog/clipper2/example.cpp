#include <clipper2/clipper.h>
#include <iostream>
#include <string>

using namespace Clipper2Lib;

// Draws the shape with letters.
void show(const std::string& title, const PathsD& shape) {
    std::cout << title << ", area " << Area(shape) << '\n';
    for (double y = 0.5; y < 10; y++) {
        for (double x = 0.25; x < 24; x += 0.5) {
            int inside = 0;
            for (const auto& path : shape)
                if (PointInPolygon(PointD(x, y), path) == PointInPolygonResult::IsInside) inside++;
            std::cout << (inside % 2 ? '#' : '.');
        }
        std::cout << '\n';
    }
}

int main() {
    PathsD house = {MakePathD({2, 4, 14, 4, 14, 9, 2, 9})};
    PathsD roof = {MakePathD({0, 5, 8, 0, 16, 5})};
    PathsD door = {MakePathD({6, 6, 10, 6, 10, 9, 6, 9})};

    auto whole = Union(house, roof, FillRule::NonZero);
    show("A house", Difference(whole, door, FillRule::NonZero));
    show("Where roof and walls overlap", Intersect(house, roof, FillRule::NonZero));
}

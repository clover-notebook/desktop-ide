#include <cmath>
#include <iomanip>
#include <iostream>
#include <meshoptimizer.h>
#include <vector>

struct Point {
    float x, y, z;
};

int main() {
    // A landscape with one round hill in the middle: most of it is flat.
    const unsigned int side = 65;
    std::vector<Point> points;
    std::vector<unsigned int> corners;
    for (unsigned int row = 0; row < side; row++)
        for (unsigned int column = 0; column < side; column++) {
            float across = (column - 32.0f) / 12, along = (row - 32.0f) / 12;
            unsigned int here = (unsigned int)points.size();
            points.push_back({(float)column, 9 * std::exp(-across * across - along * along), (float)row});
            if (column + 1 < side && row + 1 < side)
                corners.insert(corners.end(), {here, here + side, here + 1, here + 1, here + side, here + side + 1});
        }

    std::cout << "All triangles:     " << corners.size() / 3 << '\n';
    for (float mistake : {0.001f, 0.01f, 0.05f}) {
        std::vector<unsigned int> simple(corners.size());
        std::size_t left = meshopt_simplify(simple.data(), corners.data(), corners.size(), &points[0].x, points.size(),
                                            sizeof(Point), 0, mistake);
        std::cout << "Up to " << std::setw(3) << mistake * 100 << " % wrong:  " << left / 3 << '\n';
    }

    // The same triangles in an order that lets the graphics card reuse its work.
    auto work = [&] {
        return meshopt_analyzeVertexCache(corners.data(), corners.size(), points.size(), 16, 0, 0).acmr;
    };
    std::cout << std::setprecision(2) << "Points to work out for each triangle: " << work();
    meshopt_optimizeVertexCache(corners.data(), corners.data(), corners.size(), points.size());
    std::cout << " before, " << work() << " after\n";
}

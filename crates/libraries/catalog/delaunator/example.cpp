#include <delaunator.hpp>
#include <iostream>
#include <vector>

int main() {
    // One x and one y for each place on the map
    std::vector<double> places = {0, 0, 10, 0, 10, 8, 0, 8, 4, 3};
    delaunator::Delaunator map(places);

    // Three numbers are one triangle: which places are its corners.
    const auto &corners = map.triangles;
    std::cout << corners.size() / 3 << " triangles between 5 places\n";
    double sum = 0;
    for (std::size_t i = 0; i < corners.size(); i += 3) {
        double x[3], y[3];
        for (int j = 0; j < 3; j++) {
            x[j] = places[2 * corners[i + j]];
            y[j] = places[2 * corners[i + j] + 1];
        }
        double area = ((x[2] - x[0]) * (y[1] - y[0]) - (x[1] - x[0]) * (y[2] - y[0])) / 2;
        sum += area < 0 ? -area : area;
        std::cout << "  places " << corners[i] << ", " << corners[i + 1] << " and " << corners[i + 2] << '\n';
    }
    std::cout << "Together they cover " << sum << " of 80\n";
}

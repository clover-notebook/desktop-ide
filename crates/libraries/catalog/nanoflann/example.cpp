#include <cmath>
#include <iostream>
#include <nanoflann.hpp>
#include <string>
#include <vector>

struct City {
    std::string name;
    double x, y; // in kilometers
};

// Tells nanoflann how to read our own list.
struct Map {
    std::vector<City> cities;

    size_t kdtree_get_point_count() const { return cities.size(); }
    double kdtree_get_pt(size_t index, size_t direction) const {
        return direction == 0 ? cities[index].x : cities[index].y;
    }
    template <class Box>
    bool kdtree_get_bbox(Box &) const { return false; }
};

int main() {
    Map map{{{"Lyon", 480, 210}, {"Paris", 310, 560}, {"Lille", 340, 760}, {"Nantes", 20, 380}, {"Nice", 720, 40}}};

    using Distance = nanoflann::L2_Simple_Adaptor<double, Map>;
    nanoflann::KDTreeSingleIndexAdaptor<Distance, Map, 2> tree(2, map);

    double here[] = {330, 600};
    std::vector<std::uint32_t> found(3);
    std::vector<double> squares(3);
    size_t count = tree.knnSearch(here, 3, found.data(), squares.data());

    std::cout << "The nearest cities:\n";
    for (size_t i = 0; i < count; i++)
        std::cout << "  " << map.cities[found[i]].name << ", " << std::round(std::sqrt(squares[i])) << " km\n";
}

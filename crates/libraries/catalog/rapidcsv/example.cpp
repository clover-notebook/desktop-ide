#include <iostream>
#include <numeric>
#include <rapidcsv.h>
#include <sstream>
#include <string>
#include <vector>

int main() {
    // A file works the same: rapidcsv::Document table("trees.csv", ...)
    std::istringstream file(
        "tree,height,age\n"
        "oak,21.5,140\n"
        "birch,17,45\n"
        "\"willow, old\",12.5,80\n");
    rapidcsv::Document table(file, rapidcsv::LabelParams(0, 0));

    auto heights = table.GetColumn<double>("height");
    double sum = std::accumulate(heights.begin(), heights.end(), 0.0);
    std::cout << heights.size() << " trees, on average " << sum / heights.size() << " m high\n";

    for (const auto& name : table.GetRowNames())
        std::cout << name << " is " << table.GetCell<int>("age", name) << " years old\n";

    table.SetCell<double>("height", "birch", 17.8);
    table.InsertRow<std::string>(3, {"9", "12"}, "cherry");
    std::cout << '\n';
    table.Save(std::cout);
}

#include <iostream>
#include <nlohmann/json.hpp>

using json = nlohmann::json;

int main() {
    json scores = json::parse(R"({"Ada": 12, "Alan": 9})");
    scores["Grace"] = 15;
    for (auto& [name, points] : scores.items()) std::cout << name << " has " << points << " points\n";

    json game = {{"name", "Clover"}, {"size", {800, 450}}, {"scores", scores}};
    std::cout << game.dump(2) << '\n';
}

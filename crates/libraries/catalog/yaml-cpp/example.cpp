#include <iostream>
#include <string>
#include <yaml-cpp/yaml.h>

int main() {
    // Usually this comes from a file, with YAML::LoadFile.
    YAML::Node recipe = YAML::Load(R"(
name: Pancakes
minutes: 20
needs:
  - flour
  - milk
  - eggs
)");
    std::cout << recipe["name"].as<std::string>() << " in " << recipe["minutes"].as<int>() << " minutes\n";
    for (const auto &thing : recipe["needs"]) std::cout << "- " << thing.as<std::string>() << '\n';

    recipe["minutes"] = 25;
    recipe["needs"].push_back("sugar");
    std::cout << "\nThe changed file:\n" << recipe << '\n';
}

#include <iostream>
#include <string_view>
#include <toml++/toml.hpp>

int main() {
    // Usually this comes from a file, with toml::parse_file.
    constexpr std::string_view text = R"(
        title = "Space game"

        [window]
        width = 1280
        full_screen = false

        [player]
        name = "Ada"
        colors = ["red", "gold"]
    )";

    try {
        auto settings = toml::parse(text);
        std::cout << settings["title"].value_or("no title") << '\n';
        // The last value counts when the file has none.
        std::cout << settings["window"]["width"].value_or(800) << " x " << settings["window"]["height"].value_or(600) << '\n';
        if (auto colors = settings["player"]["colors"].as_array())
            for (auto &color : *colors) std::cout << "color: " << color.value_or("") << '\n';

        settings["window"].as_table()->insert_or_assign("full_screen", true);
        std::cout << "\n[window]\n" << *settings["window"].as_table() << '\n';
    } catch (const toml::parse_error &problem) {
        std::cout << "Line " << problem.source().begin.line << ": " << problem.description() << '\n';
        return 1;
    }
}

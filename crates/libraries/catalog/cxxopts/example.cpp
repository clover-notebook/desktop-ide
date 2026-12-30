#include <cxxopts.hpp>
#include <iostream>
#include <string>

int main(int argc, char** argv) {
    cxxopts::Options options("tree", "Draws a tree in the terminal");
    options.add_options()
        ("s,size", "How many rows it has", cxxopts::value<int>()->default_value("6"))
        ("l,leaf", "The letter of a leaf", cxxopts::value<std::string>()->default_value("*"))
        ("h,help", "Shows this text");

    // Give the program arguments such as --size 12 --leaf o
    try {
        auto chosen = options.parse(argc, argv);
        if (chosen.count("help")) {
            std::cout << options.help();
            return 0;
        }
        int size = chosen["size"].as<int>();
        auto leaf = chosen["leaf"].as<std::string>();
        for (int row = 0; row < size; row++) {
            std::cout << std::string(size - row, ' ');
            for (int i = 0; i <= row; i++) std::cout << leaf << ' ';
            std::cout << '\n';
        }
        std::cout << std::string(size, ' ') << "|\n\n" << options.help();
    } catch (const cxxopts::exceptions::exception& mistake) {
        std::cout << mistake.what() << "\n\n" << options.help();
        return 1;
    }
}

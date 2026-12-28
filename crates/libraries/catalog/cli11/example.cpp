#include <CLI/CLI.hpp>
#include <iostream>
#include <string>

// Try it with arguments, such as: --name Ada --times 3
int main(int argc, char** argv) {
    CLI::App app("Greets someone");
    std::string name = "you";
    int times = 1;
    app.add_option("-n,--name", name, "Who to greet");
    app.add_option("-t,--times", times, "How often")->check(CLI::Range(1, 10));
    CLI11_PARSE(app, argc, argv);

    for (int i = 0; i < times; i++) std::cout << "Hello " << name << "!\n";
}

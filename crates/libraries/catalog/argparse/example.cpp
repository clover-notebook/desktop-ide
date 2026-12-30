#include <argparse/argparse.hpp>
#include <iostream>

int main(int argc, char** argv) {
    argparse::ArgumentParser program("timer", "1.0");
    program.add_description("Counts down before something starts.");
    program.add_argument("seconds").help("where it starts").default_value(5).scan<'i', int>();
    program.add_argument("-s", "--step").help("how much it goes down each time").default_value(1).scan<'i', int>();
    program.add_argument("--quiet").help("says nothing at the end").flag();

    // Give the program arguments such as 10 --step 2
    try {
        program.parse_args(argc, argv);
    } catch (const std::exception& mistake) {
        std::cerr << mistake.what() << "\n\n" << program;
        return 1;
    }
    int step = program.get<int>("--step");
    for (int left = program.get<int>("seconds"); left > 0; left -= step) std::cout << left << "... ";
    if (!program.get<bool>("--quiet")) std::cout << "go!";
    std::cout << "\n\n" << program;
}

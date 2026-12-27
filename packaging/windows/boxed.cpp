// try.ps1 runs this in the safe box of the installed app.
#include <fstream>
#include <iostream>
#include <stdexcept>
#include <string>

int main(int, char **arguments) {
    try {
        throw std::runtime_error(arguments[1]);
    } catch (const std::exception &error) {
        std::ifstream outside("C:/Windows/win.ini");
        std::cout << "caught " << error.what() << ", outside " << outside.is_open() << '\n';
    }
    int number = std::stoi(arguments[1]);
    std::ofstream("boxed.txt") << number * number;
    return 3;
}

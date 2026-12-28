#include <iostream>
#include <string>

#include "words.hpp"

int main(int argc, char** argv) {
    std::string text = argc > 1 ? argv[1] : "Hello from @name@!";
    std::cout << text << '\n';
    std::cout << "Words: " << count_words(text) << '\n';
}

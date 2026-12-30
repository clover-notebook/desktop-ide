#include <iostream>
#include <range/v3/all.hpp>
#include <string>
#include <vector>

int main() {
    using namespace ranges;

    // The first ten squares that end with 6.
    auto squares = views::ints(1, unreachable)
        | views::transform([](int i) { return i * i; })
        | views::filter([](int square) { return square % 10 == 6; })
        | views::take(10);
    std::cout << squares << '\n';

    std::vector<std::string> words = {"clover", "moss", "fern", "ivy", "clover", "fern", "reed"};
    words |= actions::sort | actions::unique;
    std::cout << views::all(words) << '\n';

    // Numbered lines, which C++ got only in 2023.
    for (auto [number, word] : views::enumerate(words)) {
        std::cout << number + 1 << ". " << word << '\n';
    }

    // Groups of three with their sums.
    for (auto group : views::iota(1, 10) | views::chunk(3)) {
        std::cout << group << " makes " << accumulate(group, 0) << '\n';
    }
}

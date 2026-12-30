#include <gsl/gsl>
#include <iostream>
#include <string>
#include <vector>

// Never gets a null pointer, so it doesn't have to ask.
void greet(gsl::not_null<const std::string *> name) {
    std::cout << "Hello " << *name << "!\n";
}

int sum(gsl::span<const int> numbers) {
    int all = 0;
    for (int number : numbers) all += number;
    return all;
}

int main() {
    std::string name = "Ada";
    greet(&name);

    std::vector<int> numbers{3, 1, 4, 1, 5};
    std::cout << "All: " << sum(numbers) << ", the first two: " << sum(gsl::span(numbers).first(2)) << '\n';

    // Runs at the end of main, however that comes.
    auto goodbye = gsl::finally([] { std::cout << "Goodbye\n"; });

    try {
        auto small = gsl::narrow<unsigned char>(300);
        std::cout << "It fits: " << int(small) << '\n';
    } catch (const gsl::narrowing_error &) {
        std::cout << "300 doesn't fit into a byte\n";
    }
}

#include <fmt/color.h>
#include <fmt/format.h>
#include <fmt/ranges.h>

#include <vector>

int main() {
    fmt::print("{0} times {0} is {1}\n", 7, 7 * 7);
    fmt::print("|{:<10}|{:^10}|{:>10}|\n", "left", "middle", "right");
    fmt::print("{:.3f} and {:#x}\n", 3.14159265, 255);
    fmt::print("A whole list: {}\n", std::vector{1, 2, 3, 5, 8});
    fmt::print(fg(fmt::color::medium_spring_green) | fmt::emphasis::bold, "And in color\n");
}

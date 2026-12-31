#include <boost/ut.hpp>
#include <numeric>
#include <string>

std::string shorten(int top, int bottom) {
    int common = std::gcd(top, bottom);
    return std::to_string(top / common) + "/" + std::to_string(bottom / common);
}

int main() {
    using namespace boost::ut;

    "a fraction gets as short as possible"_test = [] {
        expect(shorten(6, 8) == std::string("3/4"));
        expect(shorten(5, 7) == std::string("5/7"));
    };

    "the same works for each of these"_test = [](int times) {
        expect(shorten(2 * times, 3 * times) == std::string("2/3"));
    } | std::vector{1, 7, 100};

    "gcd knows that nothing divides both"_test = [] {
        expect(std::gcd(9, 16) == 1_i);
    };
}

#include <ctre.hpp>
#include <iostream>
#include <string_view>

int main() {
    std::string_view diary = "Rain on 2026-03-14, sun on 2026-03-15 and snow on 2026-12-24.";

    // Each pair of round brackets in the pattern is a part of the answer.
    for (auto match : ctre::search_all<R"((\d{4})-(\d{2})-(\d{2}))">(diary)) {
        auto [whole, year, month, day] = match;
        std::cout << whole << " is day " << day.to_number() << " of month " << month.to_number() << '\n';
    }

    for (std::string_view word : {"clover@example.org", "not an address"}) {
        bool fits = ctre::match<R"([\w.]+@[\w.]+\.[a-z]+)">(word);
        std::cout << word << (fits ? " looks like" : " isn't") << " a mail address\n";
    }
}

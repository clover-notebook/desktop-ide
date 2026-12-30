#include <iostream>
#include <magic_enum/magic_enum.hpp>

enum class Weather { sunny, cloudy, rain, snow };

int main() {
    auto today = Weather::rain;
    std::cout << "Today: " << magic_enum::enum_name(today) << '\n';

    std::cout << "All " << magic_enum::enum_count<Weather>() << ':';
    for (auto name : magic_enum::enum_names<Weather>()) std::cout << ' ' << name;
    std::cout << '\n';

    // Words of a person or a file become a value.
    for (auto word : {"snow", "fog"}) {
        if (auto found = magic_enum::enum_cast<Weather>(word))
            std::cout << word << " is number " << magic_enum::enum_integer(*found) << '\n';
        else
            std::cout << word << " isn't a weather\n";
    }
}

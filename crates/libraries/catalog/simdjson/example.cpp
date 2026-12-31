#include <iostream>
#include <simdjson.h>

using namespace simdjson;

int main() {
    // padded_string::load reads a file the same way.
    padded_string text = R"({
        "city": "Lisbon",
        "days": [
            { "day": "Monday", "high": 19.5, "rain": false },
            { "day": "Tuesday", "high": 17.0, "rain": true },
            { "day": "Wednesday", "high": 21.5, "rain": false }
        ]
    })"_padded;

    ondemand::parser parser;
    try {
        ondemand::document weather = parser.iterate(text);
        std::cout << "Weather in " << std::string_view(weather["city"]) << '\n';
        double sum = 0;
        int count = 0;
        for (ondemand::object day : weather["days"]) {
            std::cout << "  " << std::string_view(day["day"]) << ": ";
            double high = day["high"];
            std::cout << high << " degrees" << (bool(day["rain"]) ? ", rain" : "") << '\n';
            sum += high;
            count++;
        }
        std::cout << "On average " << sum / count << " degrees\n";
    } catch (const simdjson_error &problem) {
        std::cerr << "This isn't right: " << problem.what() << '\n';
        return 1;
    }
}

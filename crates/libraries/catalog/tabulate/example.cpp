#include <iostream>
#include <tabulate/tabulate.hpp>

int main() {
    using namespace tabulate;

    Table planets;
    planets.add_row({"Planet", "Moons", "A day lasts", "Known for"});
    planets.add_row({"Mars", "2", "24.6 hours", "The highest mountain of all planets"});
    planets.add_row({"Jupiter", "95", "9.9 hours", "A storm that is larger than the Earth"});
    planets.add_row({"Saturn", "274", "10.7 hours", "Rings of ice, only some ten meters thick"});

    planets.format().font_color(Color::white).border_color(Color::green).corner_color(Color::green);
    planets[0].format().font_style({FontStyle::bold}).font_color(Color::yellow);
    planets.column(1).format().font_align(FontAlign::right);
    // Longer texts break inside of their cell.
    planets.column(3).format().width(24);

    std::cout << planets << '\n';
}

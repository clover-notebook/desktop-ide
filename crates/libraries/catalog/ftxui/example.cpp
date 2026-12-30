#include <ftxui/dom/elements.hpp>
#include <ftxui/dom/table.hpp>
#include <ftxui/screen/screen.hpp>
#include <iostream>
#include <string>
#include <vector>

using namespace ftxui;

int main() {
    auto table = Table(std::vector<std::vector<std::string>>{
        {"Planet", "Moons", "Day"},
        {"Earth", "1", "24 h"},
        {"Mars", "2", "25 h"},
        {"Jupiter", "95", "10 h"},
    });
    table.SelectAll().Border(LIGHT);
    table.SelectAll().SeparatorVertical(LIGHT);
    table.SelectRow(0).Decorate(bold);
    table.SelectRow(0).SeparatorHorizontal(LIGHT);

    auto progress = [](const std::string &name, float part) {
        auto percent = std::to_string(static_cast<int>(part * 100)) + " %";
        return hbox({text(name) | size(WIDTH, EQUAL, 9), gauge(part) | flex, text(" " + percent)});
    };
    auto page = window(text(" Space "), vbox({
                                            table.Render() | hcenter,
                                            separator(),
                                            progress("Fuel", 0.75f),
                                            progress("Oxygen", 0.4f),
                                        }));

    auto screen = Screen::Create(Dimension::Fixed(44), Dimension::Fit(page));
    Render(screen, page);
    std::cout << screen.ToString() << '\n';
}

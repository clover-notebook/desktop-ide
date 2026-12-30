#include <cmath>
#include <ftxui/component/component.hpp>
#include <ftxui/component/screen_interactive.hpp>
#include <ftxui/dom/elements.hpp>
#include <string>
#include <vector>

using namespace ftxui;

// A player without music. Arrow keys, Tab and the mouse work everywhere.
int main() {
    auto screen = ScreenInteractive::Fullscreen();
    std::vector<std::string> songs = {"Morning rain", "Northern lights", "Paper boats", "The long way home", "Clover fields"};
    int song = 1, volume = 70, speed = 40;
    bool plays = true, repeats = false;

    auto list = Menu(&songs, &song);
    auto loudness = Slider("Volume ", &volume, 0, 100, 1);
    auto pace = Slider("Speed  ", &speed, 0, 100, 1);
    auto play = Checkbox("Play", &plays);
    auto again = Checkbox("Repeat", &repeats);
    auto leave = Button("Quit", screen.ExitLoopClosure(), ButtonOption::Animated(Color::RGB(0, 131, 93)));
    auto controls = Container::Vertical({loudness, pace, Container::Horizontal({play, again}), leave});
    auto parts = Container::Horizontal({list, controls});

    auto wave = [&](int width, int height) {
        std::vector<int> bars(static_cast<std::size_t>(width));
        for (int x = 0; x < width; x++) {
            double at = x * (speed + 20) / 600.0 + song;
            double level = plays ? 0.5 + 0.3 * std::sin(at) + 0.2 * std::sin(at * 2.7) : 0;
            bars[static_cast<std::size_t>(x)] = static_cast<int>(level * height * volume / 100);
        }
        return bars;
    };
    auto page = Renderer(parts, [&] {
        auto left = window(text(" Songs "), list->Render() | flex) | size(WIDTH, EQUAL, 26);
        auto sound = window(text(" " + songs[static_cast<std::size_t>(song)] + " "),
                            graph(wave) | color(LinearGradient(270, Color::RGB(0, 131, 93), Color::RGB(10, 226, 162))) | flex);
        auto below = window(text(" Sound "), vbox({
                                                 loudness->Render(),
                                                 pace->Render(),
                                                 hbox({play->Render(), text("   "), again->Render()}),
                                                 leave->Render() | size(WIDTH, EQUAL, 12),
                                             }));
        return hbox({left, vbox({sound | flex, below}) | flex});
    });
    screen.Loop(page);
}

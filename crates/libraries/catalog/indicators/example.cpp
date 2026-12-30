#include <chrono>
#include <indicators/indicators.hpp>
#include <iostream>
#include <thread>

int main() {
    using namespace indicators;
    ProgressBar bar{
        option::BarWidth{40},
        option::Start{"["},
        option::Fill{"="},
        option::Lead{">"},
        option::Remainder{" "},
        option::End{"]"},
        option::ForegroundColor{Color::green},
        option::ShowPercentage{true},
        option::PrefixText{"Watering the clover "},
    };
    show_console_cursor(false);
    for (int percent = 0; percent <= 100; percent += 4) {
        bar.set_progress(percent);
        std::this_thread::sleep_for(std::chrono::milliseconds(40));
    }
    show_console_cursor(true);
    std::cout << "It has four leaves now.\n";
}

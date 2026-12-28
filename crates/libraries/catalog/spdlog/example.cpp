#include <spdlog/spdlog.h>

int main() {
    spdlog::set_level(spdlog::level::debug);
    spdlog::info("Opened {} files in {:.2f} seconds", 3, 0.125);
    spdlog::warn("The disk is {} % full", 91);
    spdlog::debug("Only shown while the level is debug");

    spdlog::set_pattern("[%H:%M:%S] %^%v%$");
    spdlog::error("With a shorter form");
}

#include "imgui.h"
#include "window.hpp"

int main() {
    int presses = 0;

    return show_window("@name@", [&] {
        if (ImGui::Button("Press me")) {
            presses++;
        }
        ImGui::SameLine();
        ImGui::Text("%d times", presses);
    });
}

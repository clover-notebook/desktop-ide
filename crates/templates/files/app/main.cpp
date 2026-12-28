#include <string>

#include "imgui.h"
#include "imgui_stdlib.h"
#include "tasks.hpp"
#include "window.hpp"

int main() {
    Tasks tasks;
    tasks.add("Change this window");
    std::string name;

    return show_window("@name@", [&] {
        bool is_entered =
            ImGui::InputTextWithHint("##name", "Something to do", &name, ImGuiInputTextFlags_EnterReturnsTrue);
        ImGui::SameLine();
        if (ImGui::Button("Add") || is_entered) {
            tasks.add(name);
            name.clear();
            ImGui::SetKeyboardFocusHere(-1);
        }

        for (std::size_t i = 0; i < tasks.all().size(); i++) {
            Task& task = tasks.all()[i];
            // Two tasks can have the same name.
            ImGui::PushID(static_cast<int>(i));
            ImGui::Checkbox(task.name.c_str(), &task.is_done);
            ImGui::PopID();
        }

        ImGui::Separator();
        ImGui::Text("%zu left", tasks.left());
        ImGui::SameLine();
        if (ImGui::Button("Remove finished")) {
            tasks.remove_done();
        }
    });
}

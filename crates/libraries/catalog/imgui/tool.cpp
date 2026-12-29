#include <GLFW/glfw3.h>
#include <cmath>
#include <cstdio>

#include "imgui.h"
#include "imgui_impl_glfw.h"
#include "imgui_impl_opengl3.h"

struct Thing {
    char name[32];
    float place[2];
    int health;
    bool is_shown;
};

// What tools of games look like: values to change, a list, and a view of the result.
int main() {
    if (!glfwInit()) return 1;
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 2);
    glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
    glfwWindowHint(GLFW_OPENGL_FORWARD_COMPAT, GLFW_TRUE);
    GLFWwindow* window = glfwCreateWindow(960, 600, "A tool", nullptr, nullptr);
    if (!window) {
        std::puts("This computer can't open a window with OpenGL 3.2.");
        return 1;
    }
    glfwMakeContextCurrent(window);
    glfwSwapInterval(1);
    ImGui::CreateContext();
    ImGui::GetIO().IniFilename = nullptr;
    ImGui_ImplGlfw_InitForOpenGL(window, true);
    ImGui_ImplOpenGL3_Init("#version 150");

    Thing things[] = {{"Player", {0.2f, 0.7f}, 90, true},
                      {"Tree", {0.45f, 0.35f}, 40, true},
                      {"Enemy", {0.75f, 0.6f}, 60, true},
                      {"Treasure", {0.85f, 0.2f}, 25, true}};
    int chosen = 0;
    float color[3] = {0.04f, 0.89f, 0.64f};
    float size = 26;
    while (!glfwWindowShouldClose(window)) {
        glfwPollEvents();
        ImGui_ImplOpenGL3_NewFrame();
        ImGui_ImplGlfw_NewFrame();
        ImGui::NewFrame();

        ImGui::SetNextWindowPos({20, 20}, ImGuiCond_FirstUseEver);
        ImGui::SetNextWindowSize({290, 560}, ImGuiCond_FirstUseEver);
        ImGui::Begin("Things");
        if (ImGui::BeginTable("list", 3, ImGuiTableFlags_RowBg | ImGuiTableFlags_Borders)) {
            ImGui::TableSetupColumn("Name");
            ImGui::TableSetupColumn("Health");
            ImGui::TableSetupColumn("Shown", ImGuiTableColumnFlags_WidthFixed);
            ImGui::TableHeadersRow();
            for (int i = 0; i < 4; i++) {
                ImGui::PushID(i);
                ImGui::TableNextColumn();
                if (ImGui::Selectable(things[i].name, chosen == i)) chosen = i;
                ImGui::TableNextColumn();
                ImGui::ProgressBar(things[i].health / 100.f, {-1, 0});
                ImGui::TableNextColumn();
                ImGui::Checkbox("##shown", &things[i].is_shown);
                ImGui::PopID();
            }
            ImGui::EndTable();
        }
        Thing& thing = things[chosen];
        ImGui::SeparatorText(thing.name);
        ImGui::InputText("Name", thing.name, sizeof thing.name);
        ImGui::SliderFloat2("Place", thing.place, 0, 1);
        ImGui::SliderInt("Health", &thing.health, 0, 100);
        ImGui::SeparatorText("All");
        ImGui::SliderFloat("Size", &size, 5, 60);
        ImGui::ColorPicker3("##color", color, ImGuiColorEditFlags_PickerHueWheel | ImGuiColorEditFlags_NoInputs);
        ImGui::End();

        ImGui::SetNextWindowPos({330, 20}, ImGuiCond_FirstUseEver);
        ImGui::SetNextWindowSize({610, 390}, ImGuiCond_FirstUseEver);
        ImGui::Begin("View");
        ImDrawList* drawing = ImGui::GetWindowDrawList();
        const ImVec2 corner = ImGui::GetCursorScreenPos(), room = ImGui::GetContentRegionAvail();
        for (float x = 0; x < room.x; x += 30)
            drawing->AddLine({corner.x + x, corner.y}, {corner.x + x, corner.y + room.y}, IM_COL32(255, 255, 255, 18));
        for (float y = 0; y < room.y; y += 30)
            drawing->AddLine({corner.x, corner.y + y}, {corner.x + room.x, corner.y + y}, IM_COL32(255, 255, 255, 18));
        for (int i = 0; i < 4; i++) {
            if (!things[i].is_shown) continue;
            const ImVec2 place(corner.x + things[i].place[0] * room.x, corner.y + things[i].place[1] * room.y);
            drawing->AddCircleFilled(place, size, ImGui::GetColorU32({color[0], color[1], color[2], 0.35f + i * 0.2f}));
            if (chosen == i) drawing->AddCircle(place, size + 5, IM_COL32_WHITE, 0, 2);
            drawing->AddText({place.x - 20, place.y + size + 8}, IM_COL32_WHITE, things[i].name);
        }
        ImGui::End();

        ImGui::SetNextWindowPos({330, 425}, ImGuiCond_FirstUseEver);
        ImGui::SetNextWindowSize({610, 155}, ImGuiCond_FirstUseEver);
        ImGui::Begin("Time for each picture");
        float times[90];
        for (int i = 0; i < 90; i++) {
            const float at = i * 0.21f + static_cast<float>(glfwGetTime()) * 2;
            times[i] = 9 + 2 * std::sin(at) + std::sin(at * 2.7f);
        }
        ImGui::PlotHistogram("##times", times, 90, 0, "Milliseconds", 0, 16, {-1, -1});
        ImGui::End();

        ImGui::Render();
        int width, height;
        glfwGetFramebufferSize(window, &width, &height);
        glViewport(0, 0, width, height);
        glClearColor(0.07f, 0.09f, 0.11f, 1);
        glClear(GL_COLOR_BUFFER_BIT);
        ImGui_ImplOpenGL3_RenderDrawData(ImGui::GetDrawData());
        glfwSwapBuffers(window);
    }
    ImGui_ImplOpenGL3_Shutdown();
    ImGui_ImplGlfw_Shutdown();
    ImGui::DestroyContext();
    glfwTerminate();
}

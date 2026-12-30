#include <cmath>
#include <imgui.h>
#include <raylib.h>
#include <rlImGui.h>

int main() {
    SetConfigFlags(FLAG_MSAA_4X_HINT);
    InitWindow(960, 600, "rlImGui");
    SetTargetFPS(60);
    rlImGuiSetup(true);

    float speed = 1, size = 14;
    int count = 60;
    float color[3] = {0.04f, 0.89f, 0.64f};
    double time = 0;

    while (!WindowShouldClose()) {
        time += GetFrameTime() * speed;
        BeginDrawing();
        ClearBackground({18, 20, 28, 255});
        for (int i = 0; i < count; i++) {
            double turn = i * 2.4 + time;
            float far = 30 * std::sqrt(static_cast<float>(i));
            Vector2 place = {620 + far * static_cast<float>(std::cos(turn)), 300 + far * static_cast<float>(std::sin(turn))};
            Color shown = ColorFromNormalized({color[0], color[1], color[2], 1 - i / (count * 1.3f)});
            DrawCircleV(place, size, shown);
        }

        rlImGuiBegin();
        ImGui::SetNextWindowPos({30, 40}, ImGuiCond_FirstUseEver);
        ImGui::SetNextWindowSize({310, 240}, ImGuiCond_FirstUseEver);
        ImGui::Begin("Sunflower");
        ImGui::SliderInt("Seeds", &count, 1, 120);
        ImGui::SliderFloat("Size", &size, 2, 30);
        ImGui::SliderFloat("Speed", &speed, -4, 4);
        ImGui::ColorEdit3("Color", color);
        if (ImGui::Button("Stand still")) speed = 0;
        ImGui::Text("%d pictures a second", GetFPS());
        ImGui::End();
        rlImGuiEnd();
        EndDrawing();
    }
    rlImGuiShutdown();
    CloseWindow();
}

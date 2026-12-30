#include <GLFW/glfw3.h>
#include <cmath>

#include "imgui.h"
#include "imgui_impl_glfw.h"
#include "imgui_impl_opengl3.h"
#include "implot3d.h"

int main() {
    if (!glfwInit()) return 1;
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 2);
    glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
    glfwWindowHint(GLFW_OPENGL_FORWARD_COMPAT, GLFW_TRUE);
    GLFWwindow* window = glfwCreateWindow(900, 560, "ImPlot3D", nullptr, nullptr);
    if (!window) return 1;
    glfwMakeContextCurrent(window);
    glfwSwapInterval(1);
    ImGui::CreateContext();
    ImPlot3D::CreateContext();
    ImGui_ImplGlfw_InitForOpenGL(window, true);
    ImGui_ImplOpenGL3_Init("#version 150");

    constexpr int side = 40;
    static float x[side * side], y[side * side], z[side * side];
    float speed = 1, time = 0;
    while (!glfwWindowShouldClose(window)) {
        glfwPollEvents();
        ImGui_ImplOpenGL3_NewFrame();
        ImGui_ImplGlfw_NewFrame();
        ImGui::NewFrame();

        time += ImGui::GetIO().DeltaTime * speed;
        for (int i = 0; i < side * side; i++) {
            x[i] = static_cast<float>(i % side) / (side - 1) * 8 - 4;
            y[i] = static_cast<float>(i / side) / (side - 1) * 8 - 4;
            const float distance = std::hypot(x[i], y[i]);
            z[i] = std::cos(distance * 2 - time * 2) * std::exp(-distance / 3);
        }
        ImGui::SetNextWindowPos(ImVec2(20, 20), ImGuiCond_FirstUseEver);
        ImGui::SetNextWindowSize(ImVec2(860, 520), ImGuiCond_FirstUseEver);
        ImGui::Begin("A drop in the water");
        ImGui::SliderFloat("Speed", &speed, 0, 4);
        if (ImPlot3D::BeginPlot("Turn it with the right mouse button", ImVec2(-1, -1))) {
            ImPlot3D::SetupAxes("x", "y", "Height");
            ImPlot3D::SetupAxesLimits(-4, 4, -4, 4, -1.5, 1.5);
            // The height decides the color.
            ImPlot3D::PushColormap(ImPlot3DColormap_Viridis);
            ImPlot3D::PlotSurface("Water", x, y, z, side, side);
            ImPlot3D::PopColormap();
            ImPlot3D::EndPlot();
        }
        ImGui::End();

        ImGui::Render();
        int width, height;
        glfwGetFramebufferSize(window, &width, &height);
        glViewport(0, 0, width, height);
        glClear(GL_COLOR_BUFFER_BIT);
        ImGui_ImplOpenGL3_RenderDrawData(ImGui::GetDrawData());
        glfwSwapBuffers(window);
    }
    ImGui_ImplOpenGL3_Shutdown();
    ImGui_ImplGlfw_Shutdown();
    ImPlot3D::DestroyContext();
    ImGui::DestroyContext();
    glfwTerminate();
}

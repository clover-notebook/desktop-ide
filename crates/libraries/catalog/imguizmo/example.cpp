#include <GLFW/glfw3.h>

#include <cmath>

#include "imgui.h"
#include "imgui_impl_glfw.h"
#include "imgui_impl_opengl3.h"

#include "ImGuizmo.h"

// Matrices for a camera that looks at the middle.
static void look_at(float* view, float x, float y, float z) {
    float far = std::sqrt(x * x + y * y + z * z), side = std::sqrt(x * x + z * z);
    float forward[3] = {x / far, y / far, z / far}, right[3] = {z / side, 0, -x / side};
    float up[3] = {forward[1] * right[2], forward[2] * right[0] - forward[0] * right[2], -forward[1] * right[0]};
    for (int i = 0; i < 3; i++) {
        view[4 * i] = right[i];
        view[4 * i + 1] = up[i];
        view[4 * i + 2] = forward[i];
        view[4 * i + 3] = view[12 + i] = 0;
    }
    view[14] = -far;
    view[15] = 1;
}

int main() {
    if (!glfwInit()) return 1;
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 2);
    glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
    glfwWindowHint(GLFW_OPENGL_FORWARD_COMPAT, GLFW_TRUE);
    GLFWwindow* window = glfwCreateWindow(960, 600, "ImGuizmo", nullptr, nullptr);
    if (!window) return 1;
    glfwMakeContextCurrent(window);
    glfwSwapInterval(1);
    ImGui::CreateContext();
    ImGui_ImplGlfw_InitForOpenGL(window, true);
    ImGui_ImplOpenGL3_Init("#version 150");

    float cube[16] = {1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1};
    const float ground[16] = {1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, -0.5f, 0, 1};
    int action = 0;
    const ImGuizmo::OPERATION actions[] = {ImGuizmo::TRANSLATE, ImGuizmo::ROTATE, ImGuizmo::SCALE};

    while (!glfwWindowShouldClose(window)) {
        glfwPollEvents();
        ImGui_ImplOpenGL3_NewFrame();
        ImGui_ImplGlfw_NewFrame();
        ImGui::NewFrame();
        ImGuizmo::BeginFrame();

        ImVec2 size = ImGui::GetIO().DisplaySize;
        float view[16], projection[16] = {};
        look_at(view, 3, 2.6f, 4);
        projection[5] = 2.2f;
        projection[0] = projection[5] * size.y / size.x;
        projection[10] = -1.002f;
        projection[11] = -1;
        projection[14] = -0.2f;

        // Drag an arrow, a circle or a cube at the end of a line.
        ImGuizmo::SetRect(0, 0, size.x, size.y);
        ImGuizmo::SetDrawlist(ImGui::GetBackgroundDrawList());
        ImGuizmo::DrawGrid(view, projection, ground, 5);
        ImGuizmo::DrawCubes(view, projection, cube, 1);
        ImGuizmo::Manipulate(view, projection, actions[action], ImGuizmo::LOCAL, cube);

        ImGui::SetNextWindowPos({24, 24});
        ImGui::Begin("Cube", nullptr, ImGuiWindowFlags_AlwaysAutoResize);
        ImGui::RadioButton("Move", &action, 0);
        ImGui::RadioButton("Turn", &action, 1);
        ImGui::RadioButton("Scale", &action, 2);
        ImGui::Text("At %.2f, %.2f, %.2f", cube[12], cube[13], cube[14]);
        ImGui::End();

        ImGui::Render();
        int width, height;
        glfwGetFramebufferSize(window, &width, &height);
        glViewport(0, 0, width, height);
        glClearColor(0.11f, 0.13f, 0.16f, 1);
        glClear(GL_COLOR_BUFFER_BIT);
        ImGui_ImplOpenGL3_RenderDrawData(ImGui::GetDrawData());
        glfwSwapBuffers(window);
    }
    ImGui_ImplOpenGL3_Shutdown();
    ImGui_ImplGlfw_Shutdown();
    ImGui::DestroyContext();
    glfwTerminate();
}

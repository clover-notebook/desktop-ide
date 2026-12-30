#include <GLFW/glfw3.h>
#include <vector>

#include "imgui.h"
#include "imgui_impl_glfw.h"
#include "imgui_impl_opengl3.h"
#include "imnodes.h"

int main() {
    if (!glfwInit()) return 1;
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 2);
    glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
    glfwWindowHint(GLFW_OPENGL_FORWARD_COMPAT, GLFW_TRUE);
    GLFWwindow* window = glfwCreateWindow(960, 600, "ImNodes", nullptr, nullptr);
    if (!window) return 1;
    glfwMakeContextCurrent(window);
    glfwSwapInterval(1);
    ImGui::CreateContext();
    ImNodes::CreateContext();
    ImGui_ImplGlfw_InitForOpenGL(window, true);
    ImGui_ImplOpenGL3_Init("#version 150");

    // Each line goes from an output to an input. The input of node n is n * 10.
    struct Line { int from, to; };
    std::vector<Line> lines = {{11, 30}, {21, 31}, {32, 40}};
    ImNodes::SetNodeScreenSpacePos(1, ImVec2(60, 90));
    ImNodes::SetNodeScreenSpacePos(2, ImVec2(60, 290));
    ImNodes::SetNodeScreenSpacePos(3, ImVec2(350, 170));
    ImNodes::SetNodeScreenSpacePos(4, ImVec2(640, 210));
    float first = 3, second = 4;

    while (!glfwWindowShouldClose(window)) {
        glfwPollEvents();
        ImGui_ImplOpenGL3_NewFrame();
        ImGui_ImplGlfw_NewFrame();
        ImGui::NewFrame();
        ImGui::SetNextWindowPos(ImVec2(0, 0));
        ImGui::SetNextWindowSize(ImGui::GetIO().DisplaySize);
        ImGui::Begin("Connect the boxes", nullptr, ImGuiWindowFlags_NoResize | ImGuiWindowFlags_NoCollapse);
        ImNodes::BeginNodeEditor();

        auto begin = [](int id, const char* title) {
            ImNodes::BeginNode(id);
            ImNodes::BeginNodeTitleBar();
            ImGui::TextUnformatted(title);
            ImNodes::EndNodeTitleBar();
        };
        auto number = [&](int id, const char* title, float& value) {
            begin(id, title);
            ImNodes::BeginOutputAttribute(id * 10 + 1);
            ImGui::SetNextItemWidth(120);
            ImGui::PushID(id);
            ImGui::SliderFloat("##value", &value, 0, 10);
            ImGui::PopID();
            ImNodes::EndOutputAttribute();
            ImNodes::EndNode();
        };
        number(1, "First", first);
        number(2, "Second", second);

        // What arrives at an input.
        auto at = [&](int input) {
            for (auto [from, to] : lines)
                if (to == input) return from == 11 ? first : from == 21 ? second : 0;
            return 0.0f;
        };
        float product = at(30) * at(31);
        begin(3, "Multiply");
        for (int input : {30, 31}) {
            ImNodes::BeginInputAttribute(input);
            ImGui::Text("%.2f", at(input));
            ImNodes::EndInputAttribute();
        }
        ImNodes::BeginOutputAttribute(32);
        ImGui::Indent(60);
        ImGui::Text("Product");
        ImNodes::EndOutputAttribute();
        ImNodes::EndNode();

        begin(4, "Result");
        ImNodes::BeginInputAttribute(40);
        bool is_connected = false;
        for (auto [from, to] : lines) is_connected |= from == 32 && to == 40;
        ImGui::Text(is_connected ? "%.2f" : "nothing yet", product);
        ImNodes::EndInputAttribute();
        ImNodes::EndNode();

        for (int i = 0; i < (int)lines.size(); i++) ImNodes::Link(i, lines[i].from, lines[i].to);
        ImNodes::EndNodeEditor();

        Line fresh;
        if (ImNodes::IsLinkCreated(&fresh.from, &fresh.to)) {
            std::erase_if(lines, [&](Line old) { return old.to == fresh.to; });
            lines.push_back(fresh);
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
    ImNodes::DestroyContext();
    ImGui::DestroyContext();
    glfwTerminate();
}

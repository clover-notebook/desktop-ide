// glad comes before the window, because both know OpenGL.
#include <glad/gl.h>
#include <GLFW/glfw3.h>
#include <stdio.h>

static const char *corners = "#version 330 core\n"
                             "uniform float time;\n"
                             "out vec3 color;\n"
                             "void main() {\n"
                             "    float angle = time + float(gl_VertexID) * 2.0944;\n"
                             "    color = vec3(gl_VertexID == 0, gl_VertexID == 1, gl_VertexID == 2) * 0.8 + 0.2;\n"
                             "    gl_Position = vec4(0.8 * cos(angle), 0.8 * sin(angle), 0.0, 1.0);\n"
                             "}\n";
static const char *pixels = "#version 330 core\n"
                            "in vec3 color;\n"
                            "out vec4 result;\n"
                            "void main() {\n"
                            "    result = vec4(color, 1.0);\n"
                            "}\n";

static GLuint shader(GLenum kind, const char *source) {
    GLuint made = glCreateShader(kind);
    glShaderSource(made, 1, &source, NULL);
    glCompileShader(made);
    GLint works;
    glGetShaderiv(made, GL_COMPILE_STATUS, &works);
    if (!works) {
        char why[512];
        glGetShaderInfoLog(made, sizeof why, NULL, why);
        puts(why);
    }
    return made;
}

int main(void) {
    if (!glfwInit()) return 1;
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 3);
    glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
    glfwWindowHint(GLFW_OPENGL_FORWARD_COMPAT, GLFW_TRUE);
    GLFWwindow *window = glfwCreateWindow(560, 560, "OpenGL 3.3", NULL, NULL);
    if (!window) {
        puts("This computer can't open a window with OpenGL 3.3.");
        glfwTerminate();
        return 1;
    }
    glfwMakeContextCurrent(window);
    glfwSwapInterval(1);
    if (!gladLoadGL(glfwGetProcAddress)) return 1;

    GLuint program = glCreateProgram();
    glAttachShader(program, shader(GL_VERTEX_SHADER, corners));
    glAttachShader(program, shader(GL_FRAGMENT_SHADER, pixels));
    glLinkProgram(program);
    GLint time = glGetUniformLocation(program, "time");

    // Core OpenGL wants one of these, also when the shader makes up the corners.
    GLuint shape;
    glGenVertexArrays(1, &shape);
    glBindVertexArray(shape);

    while (!glfwWindowShouldClose(window)) {
        int width, height;
        glfwGetFramebufferSize(window, &width, &height);
        glViewport(0, 0, width, height);
        glClearColor(0.09f, 0.11f, 0.13f, 1);
        glClear(GL_COLOR_BUFFER_BIT);

        glUseProgram(program);
        glUniform1f(time, (float)glfwGetTime());
        glDrawArrays(GL_TRIANGLES, 0, 3);

        glfwSwapBuffers(window);
        glfwPollEvents();
    }
    glfwTerminate();
    return 0;
}

#include <GLFW/glfw3.h>
#include <math.h>
#include <stdio.h>

int main(void) {
    if (!glfwInit()) return 1;
    GLFWwindow *window = glfwCreateWindow(640, 480, "GLFW", NULL, NULL);
    if (!window) {
        puts("This computer can't open a window with OpenGL.");
        glfwTerminate();
        return 1;
    }
    glfwMakeContextCurrent(window);
    glfwSwapInterval(1);

    while (!glfwWindowShouldClose(window)) {
        int width, height;
        glfwGetFramebufferSize(window, &width, &height);
        glViewport(0, 0, width, height);
        glClearColor(0.09f, 0.11f, 0.13f, 1);
        glClear(GL_COLOR_BUFFER_BIT);

        // A triangle that turns, with one color at each corner
        glBegin(GL_TRIANGLES);
        for (int corner = 0; corner < 3; corner++) {
            double angle = glfwGetTime() + corner * 2.0944;
            glColor3f(corner == 0, corner == 1, corner == 2);
            glVertex2d(0.7 * cos(angle) * height / width, 0.7 * sin(angle));
        }
        glEnd();

        glfwSwapBuffers(window);
        glfwPollEvents();
        if (glfwGetKey(window, GLFW_KEY_ESCAPE) == GLFW_PRESS) break;
    }
    glfwTerminate();
    return 0;
}

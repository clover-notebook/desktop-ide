#include <GLFW/glfw3.h>
#include <stdio.h>

#include <nuklear.h>
#include <nuklear_glfw_gl2.h>

int main(void) {
    if (!glfwInit()) return 1;
    GLFWwindow *window = glfwCreateWindow(960, 600, "Nuklear", NULL, NULL);
    if (!window) return 1;
    glfwMakeContextCurrent(window);
    glfwSwapInterval(1);

    struct nk_context *nk = nk_glfw3_init(window, NK_GLFW3_INSTALL_CALLBACKS);
    struct nk_font_atlas *atlas;
    nk_glfw3_font_stash_begin(&atlas);
    struct nk_font *font = nk_font_atlas_add_default(atlas, 20, NULL);
    nk_glfw3_font_stash_end();
    nk_style_set_font(nk, &font->handle);

    struct nk_colorf sky = {0.12f, 0.35f, 0.42f, 1};
    float volume = 0.6f;
    int lives = 3, level = 0;
    nk_bool full_screen = nk_false;
    static const char *levels[] = {"Calm", "Normal", "Wild"};

    while (!glfwWindowShouldClose(window)) {
        glfwPollEvents();
        nk_glfw3_new_frame();
        if (nk_begin(nk, "Settings", nk_rect(60, 50, 380, 470),
                     NK_WINDOW_BORDER | NK_WINDOW_MOVABLE | NK_WINDOW_TITLE)) {
            nk_layout_row_dynamic(nk, 34, 3);
            for (int i = 0; i < 3; i++)
                if (nk_option_label(nk, levels[i], level == i)) level = i;
            nk_layout_row_dynamic(nk, 34, 2);
            nk_label(nk, "Volume", NK_TEXT_LEFT);
            nk_slider_float(nk, 0, &volume, 1, 0.01f);
            nk_layout_row_dynamic(nk, 34, 1);
            nk_property_int(nk, "Lives", 1, &lives, 9, 1, 0.1f);
            nk_checkbox_label(nk, "Full screen", &full_screen);
            nk_layout_row_dynamic(nk, 150, 1);
            sky = nk_color_picker(nk, sky, NK_RGB);
            nk_layout_row_dynamic(nk, 40, 1);
            if (nk_button_label(nk, "Play")) printf("Level %s with %d lives\n", levels[level], lives);
        }
        nk_end(nk);

        int width, height;
        glfwGetFramebufferSize(window, &width, &height);
        glViewport(0, 0, width, height);
        glClearColor(sky.r, sky.g, sky.b, 1);
        glClear(GL_COLOR_BUFFER_BIT);
        nk_glfw3_render(NK_ANTI_ALIASING_ON);
        glfwSwapBuffers(window);
    }
    nk_glfw3_shutdown();
    glfwTerminate();
    return 0;
}

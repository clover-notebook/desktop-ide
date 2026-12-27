#include <stdio.h>
#include "microui.h"
#include "microui_raylib.h"

int main(void) {
    static mu_Context ui;
    int count = 0;
    char text[32];
    InitWindow(480, 240, "microui");
    mu_raylib_init(&ui);
    while (!WindowShouldClose()) {
        mu_raylib_input(&ui);
        mu_begin(&ui);
        if (mu_begin_window(&ui, "Counter", mu_rect(120, 50, 240, 120))) {
            mu_layout_row(&ui, 1, (int[]){-1}, 24);
            snprintf(text, sizeof text, "Pressed %d times", count);
            mu_label(&ui, text);
            mu_layout_row(&ui, 2, (int[]){105, -1}, 28);
            if (mu_button(&ui, "Add one")) count++;
            if (mu_button(&ui, "Start again")) count = 0;
            mu_end_window(&ui);
        }
        mu_end(&ui);

        BeginDrawing();
        ClearBackground((Color){22, 24, 33, 255});
        mu_raylib_draw(&ui);
        EndDrawing();
    }
    CloseWindow();
    return 0;
}

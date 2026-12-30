#include <raygui.h>
#include <raylib.h>

int main(void) {
    InitWindow(960, 600, "raygui");
    SetTargetFPS(60);
    GuiSetStyle(DEFAULT, TEXT_SIZE, 20);

    float size = 90, sides = 6;
    bool turns = true, filled = true;
    float angle = 0;

    while (!WindowShouldClose()) {
        if (turns) angle += GetFrameTime() * 40;

        BeginDrawing();
        ClearBackground(RAYWHITE);
        GuiGroupBox((Rectangle){30, 40, 380, 300}, "Shape");
        GuiSlider((Rectangle){120, 70, 220, 32}, "Size", TextFormat("%.0f", size), &size, 20, 200);
        GuiSlider((Rectangle){120, 120, 220, 32}, "Sides", TextFormat("%.0f", sides), &sides, 3, 12);
        GuiCheckBox((Rectangle){120, 170, 28, 28}, "Turns", &turns);
        GuiCheckBox((Rectangle){120, 215, 28, 28}, "Filled", &filled);
        if (GuiButton((Rectangle){120, 270, 220, 44}, "#211#Start again")) {
            size = 90;
            sides = 6;
            angle = 0;
        }

        Vector2 middle = {690, 300};
        if (filled) DrawPoly(middle, (int)sides, size, angle, SKYBLUE);
        DrawPolyLinesEx(middle, (int)sides, size, angle, 4, DARKBLUE);
        EndDrawing();
    }
    CloseWindow();
    return 0;
}

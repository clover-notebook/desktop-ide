// One source file of a program has these two lines, as Clay itself is a single header.
#define CLAY_IMPLEMENTATION
#include <clay.h>
#include <renderers/raylib/clay_renderer_raylib.c>

#include <stdio.h>
#include <stdlib.h>

static const Clay_Color PAPER = {244, 246, 243, 255}, CARD = {255, 255, 255, 255};
static const Clay_Color INK = {38, 50, 44, 255}, LEAF = {0, 131, 93, 255}, PALE = {214, 236, 226, 255};

static void say(Clay_ErrorData mistake) {
    fprintf(stderr, "%.*s\n", (int)mistake.errorText.length, mistake.errorText.chars);
}

// Takes the room that is left, in both directions.
#define FILL {CLAY_SIZING_GROW(0), CLAY_SIZING_GROW(0)}

static void card(int index, Clay_String title, Clay_String text) {
    CLAY({
        .id = CLAY_IDI("Card", index),
        .layout = {.sizing = FILL, .padding = CLAY_PADDING_ALL(20), .childGap = 10,
                   .layoutDirection = CLAY_TOP_TO_BOTTOM},
        .backgroundColor = Clay_Hovered() ? PALE : CARD,
        .cornerRadius = CLAY_CORNER_RADIUS(14),
    }) {
        CLAY_TEXT(title, CLAY_TEXT_CONFIG({.fontSize = 30, .letterSpacing = 3, .textColor = LEAF}));
        CLAY_TEXT(text, CLAY_TEXT_CONFIG({.fontSize = 20, .letterSpacing = 2, .lineHeight = 28, .textColor = INK}));
    }
}

int main(void) {
    Clay_Raylib_Initialize(960, 600, "Clay", FLAG_WINDOW_RESIZABLE | FLAG_MSAA_4X_HINT);
    SetTargetFPS(60);
    uint32_t size = Clay_MinMemorySize();
    Clay_Arena memory = Clay_CreateArenaWithCapacityAndMemory(size, malloc(size));
    Clay_Initialize(memory, (Clay_Dimensions){960, 600}, (Clay_ErrorHandler){say});
    Font fonts[] = {GetFontDefault()};
    Clay_SetMeasureTextFunction(Raylib_MeasureText, fonts);

    while (!WindowShouldClose()) {
        // Make the window smaller: everything finds its place again.
        Vector2 mouse = GetMousePosition();
        Clay_SetLayoutDimensions((Clay_Dimensions){GetScreenWidth(), GetScreenHeight()});
        Clay_SetPointerState((Clay_Vector2){mouse.x, mouse.y}, IsMouseButtonDown(0));

        Clay_BeginLayout();
        CLAY({
            .id = CLAY_ID("Window"),
            .layout = {.sizing = FILL, .padding = CLAY_PADDING_ALL(24), .childGap = 20},
            .backgroundColor = PAPER,
        }) {
            CLAY({
                .id = CLAY_ID("Side"),
                .layout = {.sizing = {CLAY_SIZING_FIXED(200), CLAY_SIZING_GROW(0)}, .padding = CLAY_PADDING_ALL(20)},
                .backgroundColor = LEAF,
                .cornerRadius = CLAY_CORNER_RADIUS(14),
            }) {
                CLAY_TEXT(CLAY_STRING("200 wide"), CLAY_TEXT_CONFIG({.fontSize = 30, .letterSpacing = 3, .textColor = CARD}));
            }
            CLAY({
                .id = CLAY_ID("Rest"),
                .layout = {.sizing = FILL, .childGap = 20, .layoutDirection = CLAY_TOP_TO_BOTTOM},
            }) {
                card(0, CLAY_STRING("Grows"),
                     CLAY_STRING("This part takes the room that is left, and its text breaks where the card ends."));
                CLAY({.id = CLAY_ID("Row"), .layout = {.sizing = FILL, .childGap = 20}}) {
                    card(1, CLAY_STRING("Half"), CLAY_STRING("Two cards share a row."));
                    card(2, CLAY_STRING("Half"), CLAY_STRING("Point at one of them."));
                }
            }
        }
        Clay_RenderCommandArray commands = Clay_EndLayout();

        BeginDrawing();
        ClearBackground(RAYWHITE);
        Clay_Raylib_Render(commands, fonts);
        EndDrawing();
    }
    Clay_Raylib_Close();
    return 0;
}

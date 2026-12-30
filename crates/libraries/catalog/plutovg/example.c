#include <plutovg.h>
#include <stdio.h>

int main(void) {
    plutovg_surface_t *picture = plutovg_surface_create(400, 260);
    plutovg_canvas_t *canvas = plutovg_canvas_create(picture);

    // The sky goes from blue to orange.
    plutovg_gradient_stop_t sky[] = {
        {0.0f, {0.10f, 0.16f, 0.36f, 1}},
        {1.0f, {0.98f, 0.60f, 0.36f, 1}},
    };
    plutovg_canvas_set_linear_gradient(canvas, 0, 0, 0, 200, PLUTOVG_SPREAD_METHOD_PAD, sky, 2, NULL);
    plutovg_canvas_fill_rect(canvas, 0, 0, 400, 260);

    plutovg_canvas_set_rgb(canvas, 1.0f, 0.86f, 0.52f);
    plutovg_canvas_arc(canvas, 280, 150, 42, 0, PLUTOVG_TWO_PI, 0);
    plutovg_canvas_fill(canvas);

    // Three rows of hills, each darker than the one behind it
    for (int row = 0; row < 3; row++) {
        float top = 160 + row * 28.0f, shade = 0.34f - row * 0.1f;
        plutovg_canvas_set_rgb(canvas, shade * 0.8f, shade, shade * 1.3f);
        plutovg_canvas_move_to(canvas, -40.0f * row, 260);
        for (float x = -40.0f * row; x < 400; x += 160)
            plutovg_canvas_cubic_to(canvas, x + 40, top - 40, x + 110, top - 30, x + 160, top + 30);
        plutovg_canvas_line_to(canvas, 460, 260);
        plutovg_canvas_fill(canvas);
    }

    bool saved = plutovg_surface_write_to_png(picture, "evening.png");
    puts(saved ? "Look at evening.png" : "The picture can't be saved here");
    plutovg_canvas_destroy(canvas);
    plutovg_surface_destroy(picture);
    return saved ? 0 : 1;
}

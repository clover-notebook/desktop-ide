#include <stdio.h>
#include <hb.h>
#include <hb-ft.h>

static const char *FONTS[] = {
    "C:/Windows/Fonts/arial.ttf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
};

int main(void) {
    FT_Library library;
    FT_Face face = NULL;
    if (FT_Init_FreeType(&library)) return 1;
    for (size_t i = 0; i < sizeof FONTS / sizeof *FONTS && !face; i++) {
        if (FT_New_Face(library, FONTS[i], 0, &face)) face = NULL;
    }
    if (!face) {
        puts("None of the fonts is on this computer. Write the place of one in FONTS.");
        return 0;
    }
    FT_Set_Char_Size(face, 0, 32 * 64, 0, 0);

    // Letters such as A and V move closer, and accents land on their letter.
    hb_font_t *font = hb_ft_font_create_referenced(face);
    hb_buffer_t *text = hb_buffer_create();
    hb_buffer_add_utf8(text, "AVATAR e\u0301", -1, 0, -1);
    hb_buffer_guess_segment_properties(text);
    hb_shape(font, text, NULL, 0);

    unsigned count;
    hb_glyph_info_t *shapes = hb_buffer_get_glyph_infos(text, &count);
    hb_glyph_position_t *places = hb_buffer_get_glyph_positions(text, &count);
    float x = 0;
    for (unsigned i = 0; i < count; i++) {
        char name[32];
        hb_font_get_glyph_name(font, shapes[i].codepoint, name, sizeof name);
        printf("%-8s at %6.1f\n", name, x);
        x += places[i].x_advance / 64.0f;
    }
    hb_buffer_destroy(text);
    hb_font_destroy(font);
    FT_Done_Face(face);
    FT_Done_FreeType(library);
    return 0;
}

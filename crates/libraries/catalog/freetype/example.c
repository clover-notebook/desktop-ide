#include <stdio.h>
#include <ft2build.h>
#include FT_FREETYPE_H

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
    FT_Face font = NULL;
    if (FT_Init_FreeType(&library)) return 1;
    for (size_t i = 0; i < sizeof FONTS / sizeof *FONTS && !font; i++) {
        if (FT_New_Face(library, FONTS[i], 0, &font)) font = NULL;
    }
    if (!font) {
        puts("None of the fonts is on this computer. Write the place of one in FONTS.");
        return 0;
    }

    printf("%s\n", font->family_name);
    FT_Set_Pixel_Sizes(font, 48, 24);
    if (FT_Load_Char(font, 'C', FT_LOAD_RENDER)) return 1;
    FT_Bitmap *letter = &font->glyph->bitmap;
    for (unsigned row = 0; row < letter->rows; row++) {
        for (unsigned column = 0; column < letter->width; column++) {
            putchar(" .:+#"[letter->buffer[row * letter->pitch + column] / 52]);
        }
        putchar('\n');
    }
    FT_Done_FreeType(library);
    return 0;
}

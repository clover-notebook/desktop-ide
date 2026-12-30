#include <md4c-html.h>
#include <stdio.h>
#include <string.h>

/* Gets the HTML in small pieces, one after the other. */
static void write_piece(const MD_CHAR *text, MD_SIZE size, void *file) {
    fwrite(text, 1, size, file);
}

int main(void) {
    const char *text = "# Tea\n"
                       "\n"
                       "Boil *fresh* water and wait **three** minutes.\n"
                       "\n"
                       "| Tea   | Minutes |\n"
                       "| ----- | ------: |\n"
                       "| Green |       2 |\n"
                       "| Black |       4 |\n"
                       "\n"
                       "- [x] Water\n"
                       "- [ ] Honey\n";
    int problem = md_html(text, (MD_SIZE)strlen(text), write_piece, stdout, MD_DIALECT_GITHUB, 0);
    return problem ? 1 : 0;
}

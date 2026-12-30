#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include "qrcodegen.h"

int main(void) {
    const char *link = "https://clover-notebook.net";
    static uint8_t code[qrcodegen_BUFFER_LEN_MAX], room[qrcodegen_BUFFER_LEN_MAX];
    if (!qrcodegen_encodeText(link, room, code, qrcodegen_Ecc_LOW, qrcodegen_VERSION_MIN,
                              qrcodegen_VERSION_MAX, qrcodegen_Mask_AUTO, true)) {
        puts("This text is too long for a QR code.");
        return 1;
    }

    // Two rows of squares fit in one line. Outside of the code, everything is light.
    int size = qrcodegen_getSize(code), edge = 2;
    for (int y = -edge; y < size + edge; y += 2) {
        for (int x = -edge; x < size + edge; x++) {
            bool above = !qrcodegen_getModule(code, x, y);
            bool below = !qrcodegen_getModule(code, x, y + 1);
            fputs(above && below ? "█" : above ? "▀" : below ? "▄" : " ", stdout);
        }
        putchar('\n');
    }
    printf("Point your phone at it: %s\n", link);
}

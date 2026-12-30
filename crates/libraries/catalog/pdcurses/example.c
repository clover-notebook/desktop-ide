#include <curses.h>
#include <stdlib.h>

#define FLAKES 120

/* Snow in the terminal, until someone presses a key. */
int main(void) {
    initscr();
    curs_set(0);
    noecho();
    timeout(60); /* getch waits at most this long, in milliseconds. */
    start_color();
    init_pair(1, COLOR_WHITE, COLOR_BLACK);
    init_pair(2, COLOR_CYAN, COLOR_BLACK);
    init_pair(3, COLOR_GREEN, COLOR_BLACK);

    int x[FLAKES], y[FLAKES];
    int key = KEY_RESIZE;
    while (key == ERR || key == KEY_RESIZE) {
        if (key == KEY_RESIZE) { /* The terminal has another size now. */
            resize_term(0, 0);
            for (int i = 0; i < FLAKES; i++) {
                x[i] = rand() % COLS;
                y[i] = rand() % LINES;
            }
        }
        erase();
        for (int i = 0; i < FLAKES; i++) {
            attrset(COLOR_PAIR(1 + i % 2) | (i % 3 ? A_NORMAL : A_BOLD));
            mvaddch(y[i], x[i], i % 3 ? '.' : '*');
            y[i] = (y[i] + 1 + i % 2) % LINES;
            x[i] = (x[i] + rand() % 3 - 1 + COLS) % COLS;
        }
        const char *tree[] = {"^", "/|\\", "/_|_\\", "/__|__\\", "|"};
        for (int row = 0; row < 5; row++) {
            int width = row == 4 ? 1 : 2 * row + 1;
            attrset(COLOR_PAIR(3) | A_BOLD);
            mvaddstr(LINES - 6 + row, (COLS - width) / 2, tree[row]);
        }
        attrset(COLOR_PAIR(1));
        box(stdscr, 0, 0);
        mvaddstr(0, 3, " Any key to stop ");
        refresh();
        key = getch();
    }
    endwin();
    return 0;
}

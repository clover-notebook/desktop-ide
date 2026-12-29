/* Before drawings.c in a program that isn't a notebook. Its output belongs to the
 * terminal, so what it draws goes into a file that the app reads meanwhile. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#if defined(_WIN32)
#include <fcntl.h>
#include <io.h>
#include <sys/stat.h>
#else
#include <fcntl.h>
#include <unistd.h>
#endif

/* The app stops reading long before. A program that never stops drawing must not
 * fill the disk. */
#define CLOVER_MOST (256LL * 1024 * 1024)

static long long clover_written;

/* Nobody reads it when something else than the app started the program. An empty name
 * says so without a word. */
static int clover_file(void) {
    static int file = -2;
    if (file == -2) {
#if defined(_WIN32)
        const wchar_t *path = _wgetenv(L"CLOVER_DRAWINGS");
        int is_alone = !path;
        file = path && *path ? _wopen(path, _O_WRONLY | _O_APPEND | _O_BINARY) : -1;
#else
        const char *path = getenv("CLOVER_DRAWINGS");
        int is_alone = !path;
        file = path && *path ? open(path, O_WRONLY | O_APPEND | O_CLOEXEC) : -1;
#endif
        if (is_alone) {
            fputs("Charts, pictures and sound show when Clover Notebook runs this program.\n",
                  stderr);
        }
    }
    return file;
}

static int clover_draws(void) { return clover_written < CLOVER_MOST && clover_file() >= 0; }

static void write_all(const char *text, int length) {
    int done = 0;
    while (done < length) {
#if defined(_WIN32)
        int written = _write(clover_file(), text + done, (unsigned)(length - done));
#else
        int written = (int)write(clover_file(), text + done, (size_t)(length - done));
#endif
        if (written <= 0) return;
        done += written;
    }
    clover_written += length;
}


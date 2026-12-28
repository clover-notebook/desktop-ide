/* The functions of plot.h, picture.h and sound.h in the app. They only send their
 * data to the app, where recorder.rs checks and collects it. A program can have a
 * function of its own with the same name, so these give way. */
#if defined(__MINGW32__) && !defined(__clang__)
/* The linker of GCC for Windows doesn't find weak functions. It gets the file drawings.ld,
 * which gives these the missing names. */
#define OURS(name) clover_##name
#else
#define OURS(name) __attribute__((weak)) name
#endif

typedef struct {
    char text[4096];
    int length;
    unsigned char rest[3];
    int count;
} clover_message;

static void clover_letters(clover_message *out, const char *letters, int count) {
    if (out->length + count > (int)sizeof out->text) {
        write_all(out->text, out->length);
        out->length = 0;
    }
    memcpy(out->text + out->length, letters, (size_t)count);
    out->length += count;
}

static void clover_group(clover_message *out) {
    static const char letters[] =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    unsigned group = (unsigned)out->rest[0] << 16;
    char four[4];
    if (out->count > 1) group |= (unsigned)out->rest[1] << 8;
    if (out->count > 2) group |= out->rest[2];
    four[0] = letters[group >> 18];
    four[1] = letters[group >> 12 & 63];
    four[2] = out->count > 1 ? letters[group >> 6 & 63] : '=';
    four[3] = out->count > 2 ? letters[group & 63] : '=';
    clover_letters(out, four, 4);
    out->count = 0;
}

/* As base64, because a program can also write to the terminal in between. */
static void clover_add(clover_message *out, const void *data, size_t size) {
    const unsigned char *bytes = (const unsigned char *)data;
    size_t i;
    for (i = 0; i < size; i++) {
        out->rest[out->count++] = bytes[i];
        if (out->count == 3) clover_group(out);
    }
}

static void clover_add_text(clover_message *out, const char *text) {
    size_t length = 0;
    while (text && length < 1024 && text[length]) length++;
    if (length) clover_add(out, text, length);
    clover_add(out, "", 1);
}

/* One at a time, also with several threads. */
static volatile char clover_busy;

static int clover_begin(clover_message *out, char what) {
    char start[] = "\033]clover;?;";
    if (!clover_draws()) return 0;
    fflush(stdout);
    while (__atomic_test_and_set(&clover_busy, __ATOMIC_ACQUIRE)) {
    }
    out->length = out->count = 0;
    start[9] = what;
    clover_letters(out, start, 11);
    return 1;
}

static void clover_send(clover_message *out) {
    if (out->count) clover_group(out);
    clover_letters(out, "\a", 1);
    write_all(out->text, out->length);
    __atomic_clear(&clover_busy, __ATOMIC_RELEASE);
}

void OURS(plot)(const char *series, double x, double y) {
    clover_message out;
    if (!clover_begin(&out, 'P')) return;
    clover_add(&out, &x, sizeof x);
    clover_add(&out, &y, sizeof y);
    clover_add_text(&out, series);
    clover_send(&out);
}

void OURS(plot_chart)(const char *title, const char *x_axis, const char *y_axis) {
    clover_message out;
    if (!clover_begin(&out, 'H')) return;
    clover_add_text(&out, title);
    clover_add_text(&out, x_axis);
    clover_add_text(&out, y_axis);
    clover_send(&out);
}

void OURS(plot_bar)(const char *series, const char *label, double value) {
    clover_message out;
    if (!clover_begin(&out, 'B')) return;
    clover_add(&out, &value, sizeof value);
    clover_add_text(&out, series);
    clover_add_text(&out, label);
    clover_send(&out);
}

void OURS(plot_histogram)(const char *series, double value) {
    clover_message out;
    if (!clover_begin(&out, 'S')) return;
    clover_add(&out, &value, sizeof value);
    clover_add_text(&out, series);
    clover_send(&out);
}

void OURS(plot_bins)(int count) {
    clover_message out;
    if (!clover_begin(&out, 'N')) return;
    clover_add(&out, &count, sizeof count);
    clover_send(&out);
}

/* Data is only read once its size makes sense. Without data, the app says what is
 * wrong and ends the program. */
void OURS(plot_heatmap)(const char *name, const double *values, int rows, int columns) {
    clover_message out;
    if (!clover_begin(&out, 'M')) return;
    clover_add(&out, &rows, sizeof rows);
    clover_add(&out, &columns, sizeof columns);
    clover_add_text(&out, name);
    if (values && rows > 0 && columns > 0 && (long long)rows * columns <= 65536)
        clover_add(&out, values, sizeof *values * (size_t)rows * (size_t)columns);
    clover_send(&out);
}

void OURS(show_picture)(const char *title, const unsigned char *pixels, int width, int height,
                            int channels) {
    clover_message out;
    if (!clover_begin(&out, 'I')) return;
    clover_add(&out, &width, sizeof width);
    clover_add(&out, &height, sizeof height);
    clover_add(&out, &channels, sizeof channels);
    clover_add_text(&out, title);
    if (pixels && width > 0 && height > 0 && width <= 4096 && height <= 4096 && channels > 0 &&
        channels <= 4)
        clover_add(&out, pixels, (size_t)width * (size_t)height * (size_t)channels);
    clover_send(&out);
}

void OURS(play_sound)(const char *title, const float *samples, int frames, int channels,
                          int rate) {
    clover_message out;
    if (!clover_begin(&out, 'A')) return;
    clover_add(&out, &frames, sizeof frames);
    clover_add(&out, &channels, sizeof channels);
    clover_add(&out, &rate, sizeof rate);
    clover_add_text(&out, title);
    if (samples && frames > 0 && channels > 0 && channels <= 2 &&
        (long long)frames * channels <= 32 * 1024 * 1024)
        clover_add(&out, samples, sizeof *samples * (size_t)frames * (size_t)channels);
    clover_send(&out);
}

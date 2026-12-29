/* Part of every program that is made of a notebook. The app writes above how many
 * cells ran before, and what the clocks said then. */
#define _GNU_SOURCE
#if defined(__wasi__)
#define TAKEN(name) clover_taken_##name
/* The names are other ones only in the code of the user. */
#undef time
#undef clock
#undef clock_gettime
#undef gettimeofday
#undef timespec_get
#else
#define TAKEN(name) name
#endif

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#if defined(_WIN32)
#include <fcntl.h>
#include <io.h>
#include <windows.h>
#define write_now(text, length) _write(1, text, (unsigned)(length))
#else
#include <sys/time.h>
#include <unistd.h>
#define write_now(text, length) write(1, text, length)
#endif
#if defined(__linux__)
#include <sys/syscall.h>
#endif

/* The debugger reads it too (`Plan::for_debugger`). */
int clover_step = -1;
static int used;
static int recorded;

/* What is about the program and not part of its output starts like a command for a
 * terminal that no terminal knows. */
static void write_all(const char *text, int length) {
    int done = 0;
    while (done < length) {
        int written = (int)write_now(text + done, (size_t)(length - done));
        if (written <= 0) return;
        done += written;
    }
}

/* Cells that ran before draw nothing again. */
static int clover_draws(void) { return clover_step >= clover_replayed; }

static void report(char what, long long value) {
    char text[64];
    write_all(text, snprintf(text, sizeof text, "\033]clover;%c;%lld\a", what, value));
}

__attribute__((constructor)) static void clover_start(void) {
#if defined(_WIN32)
    _setmode(0, _O_BINARY);
    _setmode(1, _O_BINARY);
    _setmode(2, _O_BINARY);
#endif
    /* A question shows before its answer is read, and nothing is lost in a crash. */
    setvbuf(stdout, NULL, _IONBF, 0);
}

/* Steps of the debugger go past it. */
#if defined(__clang__)
__attribute__((nodebug))
#endif
void clover_cell(int index) {
    clover_step = index;
    report('c', index);
}

/* The past gets what the clock said then. The rest is written down for later. */
static long long at(long long now) {
    if (clover_step < clover_replayed && used < clover_past_count) return clover_past[used++];
    if (clover_step >= clover_replayed && recorded < 10000) {
        recorded++;
        fflush(stdout);
        report('t', now);
    }
    return now;
}

/* Nanoseconds. */
static long long real_time(int clock_id) {
#if defined(_WIN32)
    FILETIME created, ended, kernel, user, now;
    ULARGE_INTEGER a, b;
    if (clock_id == 2) {
        GetProcessTimes(GetCurrentProcess(), &created, &ended, &kernel, &user);
        /* On Windows, clock() counts from the start, also while nothing runs. */
        GetSystemTimeAsFileTime(&now);
        a.LowPart = now.dwLowDateTime;
        a.HighPart = now.dwHighDateTime;
        b.LowPart = created.dwLowDateTime;
        b.HighPart = created.dwHighDateTime;
        return (long long)(a.QuadPart - b.QuadPart) * 100;
    }
    GetSystemTimeAsFileTime(&now);
    a.LowPart = now.dwLowDateTime;
    a.HighPart = now.dwHighDateTime;
    return (long long)(a.QuadPart - 116444736000000000ULL) * 100;
#elif defined(__APPLE__)
    return (long long)clock_gettime_nsec_np((clockid_t)clock_id);
#else
    struct timespec now = {0, 0};
#if defined(__linux__)
    if (syscall(SYS_clock_gettime, clock_id, &now) != 0) return -1;
#else
    clockid_t id = clock_id == 1 ? CLOCK_MONOTONIC : CLOCK_REALTIME;
    if (clock_gettime(id, &now) != 0) return -1;
#endif
    return (long long)now.tv_sec * 1000000000LL + now.tv_nsec;
#endif
}

#if defined(_WIN32)
#define REAL_TIME 0
#define PROGRAM_TIME 2
/* There, time() is only another way to write _time64(). Both functions come from a
 * DLL, and programs reach them by their name or through a pointer, `__imp_` and the
 * name. The linker takes these instead of the DLL. */
__time64_t clover_time64(__time64_t *result) __asm__("_time64");
__time64_t clover_time64(__time64_t *result) {
    __time64_t now = (__time64_t)(at(real_time(REAL_TIME)) / 1000000000LL);
    if (result) *result = now;
    return now;
}
__time64_t (*clover_to_time64)(__time64_t *) __asm__("__imp__time64") = clover_time64;

clock_t clover_clock(void) __asm__("clock");
clock_t (*clover_to_clock)(void) __asm__("__imp_clock") = clover_clock;
#else
#if defined(__wasi__)
#define REAL_TIME 0
#define PROGRAM_TIME 1
#else
#define REAL_TIME ((int)CLOCK_REALTIME)
#define PROGRAM_TIME ((int)CLOCK_PROCESS_CPUTIME_ID)
#endif
time_t TAKEN(time)(time_t *result) {
    time_t now = (time_t)(at(real_time(REAL_TIME)) / 1000000000LL);
    if (result) *result = now;
    return now;
}

int TAKEN(clock_gettime)(clockid_t id, struct timespec *result) {
#if defined(__wasi__)
    int number = id == CLOCK_MONOTONIC ? 1 : 0;
#else
    int number = (int)id;
#endif
    long long now = at(real_time(number));
    if (now < 0) return -1;
    result->tv_sec = (time_t)(now / 1000000000LL);
    result->tv_nsec = (long)(now % 1000000000LL);
    return 0;
}

int TAKEN(gettimeofday)(struct timeval *restrict result, void *restrict zone) {
    (void)zone;
    long long now = at(real_time(REAL_TIME));
    result->tv_sec = (time_t)(now / 1000000000LL);
    result->tv_usec = (int)(now % 1000000000LL / 1000);
    return 0;
}

int TAKEN(timespec_get)(struct timespec *result, int base) {
    if (base != 1) return 0;
    return TAKEN(clock_gettime)(CLOCK_REALTIME, result) == 0 ? base : 0;
}
#endif

#if defined(_WIN32)
clock_t clover_clock(void) {
#else
clock_t TAKEN(clock)(void) {
#endif
    long long now = at(real_time(PROGRAM_TIME));
    return (clock_t)(now / (1000000000LL / CLOCKS_PER_SEC));
}

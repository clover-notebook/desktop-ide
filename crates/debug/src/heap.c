/* Notes which memory a program has asked for, so that a drawing of its memory knows how
   long arrays are and what was freed. Linked into programs that are being debugged. The
   debugger reads `clover_blocks`, see heap.rs. */

#include <errno.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

#define MOST 1024

struct block {
    char *place;
    size_t size;
    size_t is_there;
};

__attribute__((used)) struct {
    size_t changes;
    size_t count;
    struct block all[MOST];
} clover_blocks;

static volatile int busy;

static void take(void) {
    while (__sync_lock_test_and_set(&busy, 1)) {
    }
}

static void give(void) { __sync_lock_release(&busy); }

static void add(void *memory, size_t size) {
    char *place = memory;
    if (!place) return;
    take();
    clover_blocks.changes++;
    /* What was freed there before is gone for good. */
    size_t kept = 0;
    for (size_t i = 0; i < clover_blocks.count; i++) {
        struct block it = clover_blocks.all[i];
        if (it.place >= place + size || it.place + it.size <= place)
            clover_blocks.all[kept++] = it;
    }
    if (kept == MOST) {
        size_t old = 0;
        while (old < MOST && clover_blocks.all[old].is_there) old++;
        if (old < MOST) {
            memmove(&clover_blocks.all[old], &clover_blocks.all[old + 1],
                    (MOST - old - 1) * sizeof(struct block));
            kept--;
        }
    }
    if (kept < MOST) clover_blocks.all[kept++] = (struct block){place, size, 1};
    clover_blocks.count = kept;
    give();
}

static void drop(void *memory) {
    if (!memory) return;
    take();
    for (size_t i = clover_blocks.count; i-- > 0;) {
        struct block *it = &clover_blocks.all[i];
        if (it->place == memory && it->is_there) {
            it->is_there = 0;
            clover_blocks.changes++;
            break;
        }
    }
    give();
}

/* The functions of the C library get these in front of them. On a Mac, the linker can't
   do that, but what a program defines itself is only used by the program. They are weak, so
   that a program can have its own, and hidden, because the system would put its own strdup
   in the place of a weak one that it sees. */
#ifdef __APPLE__
#include <dlfcn.h>
#define OURS(name) __attribute__((weak, visibility("hidden"))) name
/* These also stand in for those inside of the C++ library. */
#define SHARED(name) __attribute__((weak)) name
#define THEIRS(result, name, ...)                      \
    static result (*real_##name)(__VA_ARGS__);         \
    if (!real_##name)                                  \
        real_##name = (result(*)(__VA_ARGS__))dlsym(RTLD_NEXT, #name)
#define CALL(name) real_##name
#else
#define OURS(name) __wrap_##name
#define SHARED(name) __wrap_##name
#define THEIRS(result, name, ...) extern result __real_##name(__VA_ARGS__)
#define CALL(name) __real_##name
#endif

void *OURS(malloc)(size_t size) {
    THEIRS(void *, malloc, size_t);
    void *place = CALL(malloc)(size);
    add(place, size);
    return place;
}

void *OURS(calloc)(size_t count, size_t size) {
    THEIRS(void *, calloc, size_t, size_t);
    void *place = CALL(calloc)(count, size);
    add(place, count * size);
    return place;
}

void OURS(free)(void *place) {
    THEIRS(void, free, void *);
    /* Before, because another thread can get the same place right after. */
    drop(place);
    CALL(free)(place);
}

void *OURS(realloc)(void *place, size_t size) {
    THEIRS(void *, realloc, void *, size_t);
    void *moved = CALL(realloc)(place, size);
    if (moved || !size) drop(place);
    add(moved, size);
    return moved;
}

char *OURS(strdup)(const char *text) {
    THEIRS(char *, strdup, const char *);
    char *place = CALL(strdup)(text);
    if (place) add(place, strlen(place) + 1);
    return place;
}

#ifdef _MSC_VER
/* The linker for Visual Studio only puts something in front of functions that the program
   or this file names. */
__attribute__((used)) static void *const named[] = {
    (void *)malloc, (void *)calloc, (void *)realloc, (void *)free, (void *)strdup,
};
#endif

#ifndef _WIN32
char *OURS(strndup)(const char *text, size_t most) {
    THEIRS(char *, strndup, const char *, size_t);
    char *place = CALL(strndup)(text, most);
    if (place) add(place, strlen(place) + 1);
    return place;
}

void *OURS(aligned_alloc)(size_t alignment, size_t size) {
    THEIRS(void *, aligned_alloc, size_t, size_t);
    void *place = CALL(aligned_alloc)(alignment, size);
    add(place, size);
    return place;
}

/* `new` and `delete` of C++. Its library has them, so what they do inside isn't seen. On
   Windows it is a part of the program. A program in C doesn't have them. */
#ifdef __APPLE__
#define WEAK(result, name, ...) THEIRS(result, name, __VA_ARGS__)
#else
#define WEAK(result, name, ...) extern result __real_##name(__VA_ARGS__) __attribute__((weak))
#endif

#define NEW(name)                          \
    void *SHARED(name)(size_t size) {      \
        WEAK(void *, name, size_t);        \
        void *place = CALL(name)(size);    \
        add(place, size);                  \
        return place;                      \
    }
#define DELETE(name)                       \
    void SHARED(name)(void *place) {       \
        WEAK(void, name, void *);          \
        drop(place);                       \
        CALL(name)(place);                 \
    }
#define DELETE_SIZED(name)                      \
    void SHARED(name)(void *place, size_t size) { \
        WEAK(void, name, void *, size_t);       \
        drop(place);                            \
        CALL(name)(place, size);                \
    }

NEW(_Znwm)
NEW(_Znam)
DELETE(_ZdlPv)
DELETE(_ZdaPv)
DELETE_SIZED(_ZdlPvm)
DELETE_SIZED(_ZdaPvm)
#endif

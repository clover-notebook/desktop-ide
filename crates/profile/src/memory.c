/* Linked into a program whose memory is measured: notes who asked for each block and
 * whether it was given back. stacks.c comes before it, and the rest is in memory.rs.
 *
 * There is one entry for each way through the program that leads to a request, and it only
 * has sums, so a program can run for as long as it likes. */

enum {
    CURVE = 1024,
    WAYS = 128 * 1024,
    FACTS_AT = HEAD_BYTES / 8,
    CURVE_AT = FACTS_AT + 16,
    TABLE_AT = CURVE_AT + CURVE,
    ENTRIES_AT = TABLE_AT + WAYS,
};

/* In front of the curve. */
enum { NOW, MOST, BLOCKS_NOW, ALL, BLOCKS, PEAKS, STEP, LAST };

/* What each entry starts with. Then come the values of `follow`.
 *
 * `AT_PEAK` is only right if `SEEN` is the number of the newest peak. Otherwise nothing has
 * changed here since that one, and `HELD` is what counts. So a new peak costs nothing. */
enum { HASH, HELD, HELD_BLOCKS, GIVEN, GIVEN_BLOCKS, AT_PEAK, SEEN, LENGTH, VALUES };

typedef struct {
    uint64_t place, size, way;
} Block;

static uint64_t *table; /* `words`, but only one thread at a time uses it. */
static Block *blocks;
static uint64_t room, taken; /* `room` is a power of two. */
static volatile int busy;
static volatile int is_on;

static void take(void) {
    while (__sync_lock_test_and_set(&busy, 1)) {
    }
}

static void give(void) { __sync_lock_release(&busy); }

#ifdef _WIN32
static void *new_pages(uint64_t bytes) {
    return VirtualAlloc(NULL, bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
}
static void old_pages(void *pages, uint64_t bytes) {
    (void)bytes;
    VirtualFree(pages, 0, MEM_RELEASE);
}
static uint64_t now(void) {
    LARGE_INTEGER ticks, each;
    QueryPerformanceCounter(&ticks);
    QueryPerformanceFrequency(&each);
    return (uint64_t)((double)ticks.QuadPart * 1e9 / (double)each.QuadPart);
}
#else
static void *new_pages(uint64_t bytes) {
    void *pages = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    return pages == MAP_FAILED ? NULL : pages;
}
static void old_pages(void *pages, uint64_t bytes) { munmap(pages, bytes); }
static uint64_t now(void) {
    struct timespec time;
    clock_gettime(CLOCK_MONOTONIC, &time);
    return (uint64_t)time.tv_sec * 1000000000ULL + (uint64_t)time.tv_nsec;
}
#endif

static uint64_t began;

/* The most that was held in each part of the time. Before there is no more room, two parts
 * become one. */
static void draw(void) {
    uint64_t *facts = table + FACTS_AT, *curve = table + CURVE_AT;
    uint64_t passed = now() - began;
    while (passed / facts[STEP] >= CURVE) {
        for (unsigned i = 0; i < CURVE; i++) {
            uint64_t one = i < CURVE / 2 ? curve[2 * i] : 0;
            uint64_t two = i < CURVE / 2 ? curve[2 * i + 1] : 0;
            curve[i] = one > two ? one : two;
        }
        facts[LAST] /= 2;
        facts[STEP] *= 2;
    }
    uint64_t at = passed / facts[STEP];
    static uint64_t before;
    while (facts[LAST] < at)
        curve[++facts[LAST]] = before;
    before = facts[NOW];
    if (curve[at] < before)
        curve[at] = before;
}

static uint64_t slot_of(uint64_t place) {
    return (place >> 4) * 0x9e3779b97f4a7c15ULL >> 20 & (room - 1);
}

static void put(Block block) {
    uint64_t at = slot_of(block.place);
    while (blocks[at].place && blocks[at].place != block.place)
        at = (at + 1) & (room - 1);
    taken += blocks[at].place == 0;
    blocks[at] = block;
}

static int make_room(void) {
    if (taken * 2 < room)
        return 1;
    Block *old = blocks, *fresh = new_pages(room * 2 * sizeof(Block));
    if (!fresh)
        return taken + 1 < room;
    uint64_t length = room;
    blocks = fresh;
    room *= 2;
    taken = 0;
    for (uint64_t i = 0; i < length; i++)
        if (old[i].place)
            put(old[i]);
    old_pages(old, length * sizeof(Block));
    return 1;
}

/* The one with this place, which is gone afterwards. */
static Block pick(uint64_t place) {
    uint64_t at = slot_of(place);
    while (blocks[at].place != place) {
        if (!blocks[at].place)
            return (Block){0};
        at = (at + 1) & (room - 1);
    }
    Block found = blocks[at];
    taken--;
    /* Those behind it move up, so that nobody stops looking for them too early. */
    for (uint64_t next = (at + 1) & (room - 1); blocks[next].place;
         next = (next + 1) & (room - 1)) {
        uint64_t wanted = slot_of(blocks[next].place);
        if (((next - wanted) & (room - 1)) >= ((next - at) & (room - 1))) {
            blocks[at] = blocks[next];
            at = next;
        }
    }
    blocks[at] = (Block){0};
    return found;
}

/* Where the entry of this way is, or 0 when there is no more room. */
static uint64_t way_of(const uint64_t *values, unsigned count) {
    uint64_t hash = count;
    for (unsigned i = 0; i < count; i++)
        hash = (hash ^ values[i]) * 0x100000001b3ULL ^ hash >> 29;
    uint64_t slot = hash ^ hash >> 32;
    for (unsigned tries = 0; tries < WAYS / 2; tries++, slot++) {
        uint64_t *known = &table[TABLE_AT + slot % WAYS];
        if (*known) {
            uint64_t *entry = table + *known;
            if (entry[HASH] == hash && entry[LENGTH] == count &&
                !memcmp(entry + VALUES, values, count * sizeof *values))
                return *known;
            continue;
        }
        uint64_t at = table[NEXT];
        if (at + VALUES + count > FILE_BYTES / 8)
            break;
        uint64_t *entry = table + at;
        entry[HASH] = hash;
        entry[LENGTH] = count;
        memcpy(entry + VALUES, values, count * sizeof *values);
        /* Last, so that the file only has complete ones. */
        __sync_synchronize();
        table[NEXT] = at + VALUES + count;
        return *known = at;
    }
    table[IS_FULL] = 1;
    return 0;
}

/* Before anything changes in an entry. */
static void keep_peak(uint64_t *entry) {
    uint64_t newest = table[FACTS_AT + PEAKS];
    if (entry[SEEN] != newest) {
        entry[AT_PEAK] = entry[HELD];
        entry[SEEN] = newest;
    }
}

static void add(Block block, int is_new) {
    uint64_t *facts = table + FACTS_AT, *entry = table + block.way;
    if (!make_room())
        return;
    put(block);
    keep_peak(entry);
    entry[HELD] += block.size;
    entry[HELD_BLOCKS]++;
    facts[NOW] += block.size;
    facts[BLOCKS_NOW]++;
    if (is_new) {
        entry[GIVEN] += block.size;
        entry[GIVEN_BLOCKS]++;
        facts[ALL] += block.size;
        facts[BLOCKS]++;
    }
    if (facts[NOW] > facts[MOST]) {
        facts[MOST] = facts[NOW];
        facts[PEAKS]++;
    }
    draw();
}

static Block drop(void *memory) {
    Block block = {0};
    if (!memory || !is_on)
        return block;
    take();
    block = pick((uint64_t)(uintptr_t)memory);
    if (block.place) {
        uint64_t *facts = table + FACTS_AT, *entry = table + block.way;
        keep_peak(entry);
        entry[HELD] -= block.size;
        entry[HELD_BLOCKS]--;
        facts[NOW] -= block.size;
        facts[BLOCKS_NOW]--;
        draw();
    }
    give();
    return block;
}

/* For one that `drop` took too early. */
static void bring_back(Block block) {
    if (!block.place || !is_on)
        return;
    take();
    add(block, 0);
    give();
}

static void note(void *memory, uint64_t size, const uint64_t *values, unsigned count) {
    take();
    uint64_t way = way_of(values, count);
    if (way)
        add((Block){(uint64_t)(uintptr_t)memory, size, way}, 1);
    give();
}

static void start(void) {
    room = 64 * 1024;
    blocks = new_pages(room * sizeof(Block));
    if (!blocks)
        return;
    table = (uint64_t *)words;
    table[FACTS_AT + STEP] = 1000000;
    began = now();
    prepare_head();
    table[NEXT] = ENTRIES_AT;
    is_on = 1;
}

#ifndef _WIN32

/* `frame` is the one of our function that the program called. */
static __attribute__((noinline)) void note_from(void *memory, uint64_t size, uint64_t caller,
                                                const uint64_t *frame) {
    if (!memory || !is_on)
        return;
    int before = errno;
    /* The address after the call can already be in the next line. */
    Registers r = {ADDRESS(caller) - 1, (uint64_t)(frame + 2), frame[0], 0};
    uint64_t values[FACTS + MOST_FRAMES];
    unsigned count = follow(r, values);
    note(memory, size, values, count);
    errno = before;
}

#define NOTE(memory, size)                                             \
    note_from(memory, size, (uint64_t)__builtin_return_address(0),     \
              __builtin_frame_address(0))

/* What this program starts with `fork` has the same file, and must leave it alone. */
static void in_child(void) { is_on = 0; }

#ifdef __APPLE__
#include <dlfcn.h>

/* The system calls this after everything that happens to memory, if there is one. */
typedef void Logger(uint32_t, uintptr_t, uintptr_t, uintptr_t, uintptr_t, uint32_t);

static void on_memory(uint32_t kind, uintptr_t zone, uintptr_t first, uintptr_t second,
                      uintptr_t result, uint32_t skipped) {
    enum { GAVE = 2, TOOK = 4, HAS_ZONE = 8 };
    (void)zone;
    (void)skipped;
    if (!(kind & HAS_ZONE))
        return;
    if ((kind & GAVE) && (kind & TOOK)) {
        if (!result)
            return;
        drop((void *)first);
        NOTE((void *)result, second);
    } else if (kind & GAVE) {
        NOTE((void *)result, first);
    } else if (kind & TOOK) {
        drop((void *)first);
    }
}

__attribute__((constructor)) static void clover_note_memory(void) {
    Logger **logger = dlsym(RTLD_DEFAULT, "malloc_logger");
    if (!logger || !open_record("CLOVER_MEMORY"))
        return;
    pthread_atfork(NULL, NULL, in_child);
    start();
    *logger = on_memory;
}
#else
#include <dlfcn.h>

/* What a program defines itself, all libraries use too, so nothing is missed. These are
 * weak, for programs that bring functions of their own. */
#define OURS __attribute__((weak, noinline))

extern void *__libc_malloc(size_t) __attribute__((weak));
extern void *__libc_calloc(size_t, size_t) __attribute__((weak));
extern void *__libc_realloc(void *, size_t) __attribute__((weak));
extern void *__libc_memalign(size_t, size_t) __attribute__((weak));
extern void __libc_free(void *) __attribute__((weak));

/* Other C libraries than the one of GNU have only the usual names. */
#define THEIRS(result, name, ...)                                  \
    static result (*their_##name)(__VA_ARGS__);                    \
    if (!their_##name)                                             \
        their_##name = __libc_##name                               \
                           ? __libc_##name                         \
                           : (result(*)(__VA_ARGS__))dlsym(RTLD_NEXT, #name)

OURS void *malloc(size_t size) {
    THEIRS(void *, malloc, size_t);
    void *memory = their_malloc(size);
    NOTE(memory, size);
    return memory;
}

OURS void *calloc(size_t count, size_t size) {
    THEIRS(void *, calloc, size_t, size_t);
    void *memory = their_calloc(count, size);
    NOTE(memory, count * size);
    return memory;
}

OURS void free(void *memory) {
    THEIRS(void, free, void *);
    /* Before, because another thread can get the same place right after. */
    drop(memory);
    their_free(memory);
}

OURS void *realloc(void *memory, size_t size) {
    THEIRS(void *, realloc, void *, size_t);
    Block old = drop(memory);
    void *moved = their_realloc(memory, size);
    if (!moved && size)
        bring_back(old);
    NOTE(moved, size);
    return moved;
}

OURS void *memalign(size_t alignment, size_t size) {
    THEIRS(void *, memalign, size_t, size_t);
    void *memory = their_memalign(alignment, size);
    NOTE(memory, size);
    return memory;
}

OURS void *aligned_alloc(size_t alignment, size_t size) {
    THEIRS(void *, memalign, size_t, size_t);
    void *memory = their_memalign(alignment, size);
    NOTE(memory, size);
    return memory;
}

OURS int posix_memalign(void **place, size_t alignment, size_t size) {
    THEIRS(void *, memalign, size_t, size_t);
    if (alignment % sizeof(void *) || alignment & (alignment - 1) || !alignment)
        return EINVAL;
    void *memory = their_memalign(alignment, size);
    if (!memory)
        return ENOMEM;
    NOTE(memory, size);
    *place = memory;
    return 0;
}

__attribute__((constructor)) static void clover_note_memory(void) {
    if (!open_record("CLOVER_MEMORY"))
        return;
    pthread_atfork(NULL, NULL, in_child);
    start();
}
#endif

#else

/* The linker puts these in front of those of the C library, see `WATCHED` in options.rs.
 * What a library in a file of its own asks for isn't seen. */

static __declspec(noinline) void note_from(void *memory, uint64_t size, void *caller) {
    if (!memory || !is_on)
        return;
    DWORD before = GetLastError();
    void *found[FACTS + MOST_FRAMES];
    uint64_t values[FACTS + MOST_FRAMES] = {0};
    unsigned length = RtlCaptureStackBackTrace(0, MOST_FRAMES, found, NULL), first = 0;
    while (first < length && found[first] != caller)
        first++;
    unsigned count = FACTS;
    /* The address after the call can already be in the next line. */
    values[0] = (uint64_t)(uintptr_t)caller - 1;
    for (unsigned i = first + 1; i < length; i++)
        values[count++] = (uint64_t)(uintptr_t)found[i];
    note(memory, size, values, count);
    SetLastError(before);
}

#define NOTE(memory, size) note_from(memory, size, __builtin_return_address(0))
#define OURS __declspec(noinline)

void *__real_malloc(size_t);
void *__real_calloc(size_t, size_t);
void *__real_realloc(void *, size_t);
void __real_free(void *);

#ifdef _MSC_VER
/* The linker for Visual Studio only puts something in front of functions that the program
 * or this file names. */
__attribute__((used)) static void *const named[] = {
    (void *)malloc, (void *)calloc, (void *)realloc, (void *)free, (void *)strdup,
};
#endif

OURS void *__wrap_malloc(size_t size) {
    void *memory = __real_malloc(size);
    NOTE(memory, size);
    return memory;
}

OURS void *__wrap_calloc(size_t count, size_t size) {
    void *memory = __real_calloc(count, size);
    NOTE(memory, count * size);
    return memory;
}

OURS void __wrap_free(void *memory) {
    /* Before, because another thread can get the same place right after. */
    drop(memory);
    __real_free(memory);
}

OURS void *__wrap_realloc(void *memory, size_t size) {
    Block old = drop(memory);
    void *moved = __real_realloc(memory, size);
    if (!moved && size)
        bring_back(old);
    NOTE(moved, size);
    return moved;
}

OURS char *__wrap_strdup(const char *text) {
    /* The one of the system can ask our malloc, which would count it twice. */
    size_t size = strlen(text) + 1;
    char *copy = __real_malloc(size);
    if (copy)
        memcpy(copy, text, size);
    NOTE(copy, size);
    return copy;
}

__attribute__((constructor)) static void clover_note_memory(void) {
    if (open_record(L"CLOVER_MEMORY"))
        start();
}

#endif

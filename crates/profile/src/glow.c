/* Tells the app where a program is while it runs, and lets it go slower. Clang calls this
   at every block of the code (-fsanitize-coverage). What it counts is in a file that the
   app reads at the same time. Linked in for `Options::glow`. */

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/* What `glow.rs` reads. After it come the address of each block, how often each one ran,
   and whether it belongs to the project. */
struct board {
    volatile uint32_t blocks;
    /* The app has read the addresses. */
    volatile uint32_t is_read;
    /* Where this function is, which tells how far the program was moved. */
    volatile uint64_t anchor;
    /* How long the program waits at each block, in microseconds. */
    volatile uint32_t pause;
    /* The block of the project where it is, from 1 on. Only known while it goes slowly. */
    volatile uint32_t here;
};

#define HELD UINT32_MAX

static struct board *board;
static volatile uint32_t *counts;
static volatile uint8_t *is_own;
static uint32_t *first_guard, *last_guard;

#ifdef _WIN32
#include <windows.h>

static void rest(uint32_t microseconds) {
    Sleep(microseconds < 1000 ? 1 : microseconds / 1000);
}

static void *open_board(size_t size) {
    wchar_t path[1024];
    DWORD length = GetEnvironmentVariableW(L"CLOVER_GLOW", path, 1024);
    if (!length || length >= 1024)
        return NULL;
    HANDLE file = CreateFileW(path, GENERIC_READ | GENERIC_WRITE,
                              FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL,
                              OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE)
        return NULL;
    HANDLE mapping = CreateFileMappingW(file, NULL, PAGE_READWRITE, 0, (DWORD)size, NULL);
    CloseHandle(file);
    if (!mapping)
        return NULL;
    void *place = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size);
    CloseHandle(mapping);
    return place;
}
#else
#include <errno.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

static void rest(uint32_t microseconds) {
    int before = errno;
    struct timespec time = {microseconds / 1000000, (long)(microseconds % 1000000) * 1000};
    nanosleep(&time, NULL);
    errno = before;
}

static void *open_board(size_t size) {
    const char *path = getenv("CLOVER_GLOW");
    int file = path ? open(path, O_RDWR | O_CLOEXEC) : -1;
    if (file < 0)
        return NULL;
    void *place = MAP_FAILED;
    if (!ftruncate(file, (off_t)size))
        place = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
    close(file);
    return place == MAP_FAILED ? NULL : place;
}
#endif

void clover_glow_anchor(void) {}

void __sanitizer_cov_trace_pc_guard_init(uint32_t *start, uint32_t *stop) {
    /* Each file of the program asks for the same. */
    if (start == stop || first_guard)
        return;
    first_guard = start;
    last_guard = stop;
}

void __sanitizer_cov_pcs_init(const uintptr_t *start, const uintptr_t *stop) {
    if (board || !first_guard)
        return;
    size_t blocks = (size_t)(stop - start) / 2;
    if (blocks != (size_t)(last_guard - first_guard))
        return;
    size_t size = sizeof(struct board) + blocks * (sizeof(uint64_t) + sizeof(uint32_t) + 1);
    struct board *made = open_board(size);
    if (!made)
        return;
    uint64_t *addresses = (uint64_t *)(made + 1);
    counts = (volatile uint32_t *)(addresses + blocks);
    is_own = (volatile uint8_t *)(counts + blocks);
    for (size_t i = 0; i < blocks; i++) {
        addresses[i] = start[2 * i];
        first_guard[i] = (uint32_t)i + 1;
    }
    made->anchor = (uint64_t)(uintptr_t)&clover_glow_anchor;
    board = made;
    __atomic_store_n(&made->blocks, (uint32_t)blocks, __ATOMIC_RELEASE);
    /* A short program would be over before anyone looks. */
    for (int i = 0; i < 1000 && !made->is_read; i++)
        rest(5000);
}

void __sanitizer_cov_trace_pc_guard(uint32_t *guard) {
    uint32_t block = *guard;
    if (!block || !board)
        return;
    block--;
    /* Threads may lose a few, which nobody sees, and a lock would cost much more. */
    counts[block] = counts[block] + 1;
    uint32_t pause = board->pause;
    if (!pause || !is_own[block])
        return;
    board->here = block + 1;
    if (pause != HELD)
        rest(pause);
    while (board->pause == HELD)
        rest(10000);
}

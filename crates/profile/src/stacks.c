/* What sampler.c and memory.c share: the file that they write into and the way from a
 * function to those that called it. It comes before each of them.
 *
 * The file is one that the system keeps in memory, so nothing is lost when the program
 * crashes or is stopped. Nothing here may ask for memory or a lock while the program is
 * held, because the program can be in the middle of doing the same. */

#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#ifndef _DARWIN_C_SOURCE
#define _DARWIN_C_SOURCE
#endif
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum {
    FILE_BYTES = 64 * 1024 * 1024,
    HEAD_BYTES = 256 * 1024,
    TEXT_AT = 64,
    MOST_FRAMES = 200,
    MOST_MODULES = 512,
};

/* Words of the head. */
enum { MAGIC, NEXT, END, WORKED, TEXT_LENGTH, IS_FULL };

#define FACTS 4 /* pc, maybe a caller, what that one calls, what the first frame calls */

static _Atomic uint64_t *words;

typedef struct {
    uint64_t start, end;
} Range;

static Range modules[MOST_MODULES];
static unsigned module_count;

/* `path` has no line breaks in any sensible folder; read.rs ignores what it can't read. */
static void add_module(uint64_t start, uint64_t end, uint64_t slide, const char *path) {
    if (module_count == MOST_MODULES)
        return;
    uint64_t length = words[TEXT_LENGTH];
    size_t room = HEAD_BYTES - TEXT_AT - length;
    char *text = (char *)words + TEXT_AT + length;
    int written = snprintf(text, room, "%llx %llx %llx %s\n", (unsigned long long)start,
                           (unsigned long long)end, (unsigned long long)slide, path);
    if (written < 0 || (size_t)written >= room)
        return;
    words[TEXT_LENGTH] = length + (uint64_t)written;
    modules[module_count++] = (Range){start, end};
}

static void prepare_head(void) {
    words[NEXT] = HEAD_BYTES / 8;
    words[END] = FILE_BYTES / 8;
    /* "clover 1", last, so that a file with it is complete. */
    memcpy((char *)words, "clover 1", 8);
}

#ifndef _WIN32

#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <sys/mman.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#ifdef __APPLE__
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <sys/ucontext.h>
#else
#include <link.h>
#include <sys/syscall.h>
#include <ucontext.h>
#endif

/* Some processors keep a signature in the upper bits of an address. */
#ifdef __APPLE__
#define ADDRESS(value) ((value) & 0x00007fffffffffffULL)
#else
#define ADDRESS(value) ((value) & 0x0000ffffffffffffULL)
#endif

typedef struct {
    uint64_t pc, sp, fp, link;
} Registers;

/* Whether code of the program or a library is right before this address. */
static const Range *code_before(uint64_t address) {
    for (unsigned i = 0; i < module_count; i++)
        if (address >= modules[i].start + 8 && address <= modules[i].end)
            return &modules[i];
    return NULL;
}

/* Whether a function would return to this address, because a call is right before it.
 * `target` becomes what is called, or 0 if that is only known when it happens. */
static int follows_call(uint64_t address, uint64_t *target) {
    *target = 0;
    if (!code_before(address))
        return 0;
#ifdef __aarch64__
    uint32_t code;
    if (address % 4)
        return 0;
    memcpy(&code, (const void *)(address - 4), 4);
    if (code >> 26 == 0x25) {
        int64_t distance = (int64_t)((uint64_t)(code & 0x3ffffff) << 38) >> 36;
        *target = address - 4 + (uint64_t)distance;
        return 1;
    }
    return (code & 0xfefff000) == 0xd63f0000;
#else
    const uint8_t *code = (const uint8_t *)address;
    if (code[-5] == 0xe8) {
        int32_t distance;
        memcpy(&distance, code - 4, 4);
        *target = address + (uint64_t)(int64_t)distance;
        return 1;
    }
    static const int lengths[] = {2, 3, 4, 6, 7};
    for (unsigned i = 0; i < sizeof lengths / sizeof *lengths; i++)
        if (code[-lengths[i]] == 0xff && (code[1 - lengths[i]] & 0x38) == 0x10)
            return 1;
    return 0;
#endif
}

#ifndef __APPLE__
/* Reads the list of the system for the end of the memory that has this address. */
static uint64_t end_of_memory(uint64_t inside) {
    int file = open("/proc/self/maps", O_RDONLY | O_CLOEXEC);
    if (file < 0)
        return 0;
    char part[512];
    uint64_t numbers[2] = {0, 0}, found = 0;
    int which = 0;
    ssize_t length;
    while (!found && (length = read(file, part, sizeof part)) > 0) {
        for (ssize_t i = 0; i < length && !found; i++) {
            char c = part[i];
            int digit = c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
            if (which < 2 && digit >= 0) {
                numbers[which] = numbers[which] * 16 + (uint64_t)digit;
            } else if (which < 2) {
                which++;
                if (which == 2 && inside >= numbers[0] && inside < numbers[1])
                    found = numbers[1];
            } else if (c == '\n') {
                numbers[0] = numbers[1] = 0;
                which = 0;
            }
        }
    }
    close(file);
    return found;
}
#endif

static __thread uint64_t end_of_stack;

static uint64_t stack_end(uint64_t sp) {
#ifdef __APPLE__
    (void)sp;
    return (uint64_t)pthread_get_stackaddr_np(pthread_self());
#else
    /* A program with small stacks of its own goes from one to another. */
    static __thread uint64_t known_from;
    if (sp >= end_of_stack || sp < known_from) {
        end_of_stack = end_of_memory(sp);
        known_from = sp;
    }
    return end_of_stack;
#endif
}

/* Who called whom, from these registers on. `values` needs room for all of it. */
static unsigned follow(Registers r, uint64_t *values) {
    values[0] = r.pc;
    values[1] = values[2] = values[3] = 0;
    unsigned count = FACTS;
    uint64_t end = stack_end(r.sp), target;
    uint64_t from = r.sp;

    /* A function of the system, and one that has only started, has no frame of its own.
     * Its caller is then missing below. It is likely the first address on the stack that a
     * call left there, but it can also be a forgotten one, so read.rs looks closer. */
#ifdef __aarch64__
    if (follows_call(r.link, &target)) {
        values[1] = r.link;
        values[2] = target;
    }
#else
    uint64_t last = r.sp + 4096 < end ? r.sp + 4096 : end;
    for (uint64_t at = (r.sp + 7) & ~7ULL; at + 8 <= last; at += 8) {
        uint64_t word = *(const uint64_t *)at;
        if (word - modules[0].start < modules[0].end - modules[0].start &&
            follows_call(word, &target)) {
            values[1] = word;
            values[2] = target;
            from = at;
            break;
        }
    }
#endif

    uint64_t frame = r.fp;
#define IS_FRAME(at) ((at) % 8 == 0 && (at) >= from && (at) + 16 <= end)
    if (frame % 8 || frame < r.sp || frame + 16 > end ||
        !follows_call(ADDRESS(((const uint64_t *)frame)[1]), &target)) {
        /* The function used this register for something else. The next frame on the stack
         * looks like one: it leads further up and has an address after a call. */
        frame = 0;
        uint64_t last_frame = from + 16384 < end ? from + 16384 : end;
        for (uint64_t at = (from + 7) & ~7ULL; at + 16 <= last_frame; at += 8) {
            const uint64_t *two = (const uint64_t *)at;
            if (two[0] > at && two[0] % 8 == 0 && two[0] + 16 <= end &&
                follows_call(ADDRESS(two[1]), &target)) {
                frame = at;
                break;
            }
        }
    }
    from = r.sp;
    while (frame && IS_FRAME(frame) && count < FACTS + MOST_FRAMES) {
        const uint64_t *two = (const uint64_t *)frame;
        uint64_t caller = ADDRESS(two[1]);
        if (!follows_call(caller, &target))
            break;
        if (count == FACTS)
            values[3] = target;
        values[count++] = caller;
        from = frame + 16;
        frame = two[0];
    }
    return count;
}

#ifdef __APPLE__
static void add_modules(void) {
    for (uint32_t i = 0; i < _dyld_image_count(); i++) {
        const struct mach_header_64 *head = (const void *)_dyld_get_image_header(i);
        const char *next = (const char *)(head + 1);
        for (uint32_t command = 0; command < head->ncmds; command++) {
            const struct segment_command_64 *segment = (const void *)next;
            if (segment->cmd == LC_SEGMENT_64 && !strcmp(segment->segname, "__TEXT"))
                add_module((uint64_t)head, (uint64_t)head + segment->vmsize,
                           (uint64_t)_dyld_get_image_vmaddr_slide(i), _dyld_get_image_name(i));
            next += segment->cmdsize;
        }
    }
}
#else
static int add_loaded(struct dl_phdr_info *info, size_t size, void *unused) {
    (void)size;
    (void)unused;
    char program[4096];
    const char *path = info->dlpi_name;
    if (module_count == 0) {
        ssize_t length = readlink("/proc/self/exe", program, sizeof program - 1);
        program[length < 0 ? 0 : length] = 0;
        path = program;
    }
    for (int i = 0; i < info->dlpi_phnum; i++) {
        const ElfW(Phdr) *part = &info->dlpi_phdr[i];
        uint64_t start = info->dlpi_addr + part->p_vaddr;
        if (part->p_type == PT_LOAD && part->p_flags & PF_X)
            add_module(start, start + part->p_memsz, info->dlpi_addr, path);
    }
    return 0;
}

static void add_modules(void) { dl_iterate_phdr(add_loaded, NULL); }
#endif

/* The file that this variable names, in the memory of the program. */
static int open_record(const char *variable) {
    const char *path = getenv(variable);
    if (!path)
        return 0;
    int file = open(path, O_RDWR | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    /* Programs that this one starts are not measured. */
    unsetenv(variable);
    if (file < 0)
        return 0;
    void *memory = MAP_FAILED;
    if (ftruncate(file, FILE_BYTES) == 0)
        memory = mmap(NULL, FILE_BYTES, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
    close(file);
    if (memory == MAP_FAILED)
        return 0;
    words = memory;
    add_modules();
    return 1;
}

#else

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
/* After it. */
#include <psapi.h>
#include <winternl.h>

static void add_modules(void) {
    HMODULE all[MOST_MODULES];
    DWORD bytes = 0;
    if (!K32EnumProcessModules(GetCurrentProcess(), all, sizeof all, &bytes))
        return;
    for (unsigned i = 0; i < bytes / sizeof *all && i < MOST_MODULES; i++) {
        MODULEINFO facts;
        wchar_t wide[2048];
        char path[4096];
        if (!K32GetModuleInformation(GetCurrentProcess(), all[i], &facts, sizeof facts) ||
            !GetModuleFileNameW(all[i], wide, 2048) ||
            !WideCharToMultiByte(CP_UTF8, 0, wide, -1, path, sizeof path, NULL, NULL))
            continue;
        uint64_t start = (uint64_t)(ULONG_PTR)facts.lpBaseOfDll;
        add_module(start, start + facts.SizeOfImage, start, path);
    }
}

/* The file that this variable names, in the memory of the program. */
static int open_record(const wchar_t *variable) {
    static wchar_t path[4096];
    DWORD length = GetEnvironmentVariableW(variable, path, 4096);
    if (length == 0 || length >= 4096)
        return 0;
    /* Programs that this one starts are not measured. */
    SetEnvironmentVariableW(variable, NULL);
    HANDLE file = CreateFileW(path, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_DELETE,
                              NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE)
        return 0;
    HANDLE mapping = CreateFileMappingW(file, NULL, PAGE_READWRITE, 0, FILE_BYTES, NULL);
    if (mapping)
        words = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, FILE_BYTES);
    if (!words)
        return 0;
    add_modules();
    return 1;
}

#endif

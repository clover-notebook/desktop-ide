/* Linked into a program that is measured: about a thousand times in each second that the
 * program works, it writes down which functions are running. The rest is in read.rs.
 *
 * It writes into a file that the system keeps in memory, so nothing is lost when the
 * program crashes or is stopped. Nothing here may ask for memory or a lock while the
 * program is held, because the program can be in the middle of doing the same. */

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

/* Each sample starts with a word that has how many follow, the thread and how much the
 * sample counts. The highest bit is there until the sample is complete. */
#define UNFINISHED (1ULL << 63)
#define FACTS 4 /* pc, maybe a caller, what that one calls, what the first frame calls */

static _Atomic uint64_t *words;

static void write_sample(uint32_t thread, uint64_t weight, const uint64_t *values, unsigned count) {
    uint64_t at = atomic_fetch_add(&words[NEXT], count + 1);
    if (at + count + 1 > FILE_BYTES / 8) {
        atomic_store(&words[IS_FULL], 1);
        return;
    }
    uint64_t first = count | (uint64_t)(thread & 0xfffff) << 12 | (weight & 0x7fffffff) << 32;
    atomic_store(&words[at], first | UNFINISHED);
    for (unsigned i = 0; i < count; i++)
        atomic_store_explicit(&words[at + 1 + i], values[i], memory_order_relaxed);
    atomic_store(&words[at], first);
}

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

static Registers registers_of(void *context) {
    ucontext_t *c = context;
    Registers r = {0};
#if defined(__APPLE__) && defined(__aarch64__)
    r.pc = (uint64_t)__darwin_arm_thread_state64_get_pc(c->uc_mcontext->__ss);
    r.sp = (uint64_t)__darwin_arm_thread_state64_get_sp(c->uc_mcontext->__ss);
    r.fp = (uint64_t)__darwin_arm_thread_state64_get_fp(c->uc_mcontext->__ss);
    r.link = (uint64_t)__darwin_arm_thread_state64_get_lr(c->uc_mcontext->__ss);
#elif defined(__APPLE__)
    r.pc = c->uc_mcontext->__ss.__rip;
    r.sp = c->uc_mcontext->__ss.__rsp;
    r.fp = c->uc_mcontext->__ss.__rbp;
#elif defined(__aarch64__)
    r.pc = c->uc_mcontext.pc;
    r.sp = c->uc_mcontext.sp;
    r.fp = c->uc_mcontext.regs[29];
    r.link = c->uc_mcontext.regs[30];
#elif defined(__x86_64__)
    r.pc = (uint64_t)c->uc_mcontext.gregs[REG_RIP];
    r.sp = (uint64_t)c->uc_mcontext.gregs[REG_RSP];
    r.fp = (uint64_t)c->uc_mcontext.gregs[REG_RBP];
#else
#error "This kind of processor is unknown here"
#endif
    r.pc = ADDRESS(r.pc);
    r.link = ADDRESS(r.link);
    return r;
}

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

static _Atomic uint32_t threads;
static __thread uint32_t thread;

static void on_tick(int signal, siginfo_t *info, void *context) {
    (void)signal;
    (void)info;
    int before = errno;
    if (atomic_load_explicit(&words[IS_FULL], memory_order_relaxed)) {
        struct itimerval never = {0};
        setitimer(ITIMER_PROF, &never, NULL);
        errno = before;
        return;
    }
    if (thread == 0)
        thread = atomic_fetch_add(&threads, 1) + 1;
    struct timespec worked;
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &worked);
    words[WORKED] = (uint64_t)worked.tv_sec * 1000000000ULL + (uint64_t)worked.tv_nsec;

    Registers r = registers_of(context);
    uint64_t values[FACTS + MOST_FRAMES] = {r.pc};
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
    write_sample(thread, 1, values, count);
    errno = before;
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

__attribute__((constructor)) static void clover_measure(void) {
    const char *path = getenv("CLOVER_PROFILE");
    if (!path)
        return;
    int file = open(path, O_RDWR | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    /* Programs that this one starts are not measured. */
    unsetenv("CLOVER_PROFILE");
    if (file < 0)
        return;
    void *memory = MAP_FAILED;
    if (ftruncate(file, FILE_BYTES) == 0)
        memory = mmap(NULL, FILE_BYTES, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
    close(file);
    if (memory == MAP_FAILED)
        return;
    words = memory;
    add_modules();
    prepare_head();
    struct sigaction action = {0};
    action.sa_sigaction = on_tick;
    action.sa_flags = SA_SIGINFO | SA_RESTART;
    sigfillset(&action.sa_mask);
    sigaction(SIGPROF, &action, NULL);
    struct itimerval often = {{0, 1000}, {0, 1000}};
    setitimer(ITIMER_PROF, &often, NULL);
}

#else

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
/* After it. */
#include <psapi.h>
#include <winternl.h>

/* Another thread looks at those of the program: it holds one for a moment, copies its stack
 * and follows the copy, with the tables that Windows itself uses for exceptions. */

enum { STACK_BYTES = 1024 * 1024, MOST_THREADS = 256 };

typedef struct {
    HANDLE handle;
    DWORD id;
    ULONG64 cycles;
    ULONG_PTR stack_end;
    uint32_t number;
    int is_seen;
} Thread;

typedef NTSTATUS(NTAPI *NextThread)(HANDLE, HANDLE, ACCESS_MASK, ULONG, ULONG, PHANDLE);
typedef NTSTATUS(NTAPI *AskThread)(HANDLE, int, PVOID, ULONG, PULONG);

static Thread threads[MOST_THREADS];
static unsigned thread_count;
static uint32_t thread_number;
static HANDLE watcher, stop_watching;
static NextThread next_thread;
static AskThread ask_thread;
/* The rest is empty, for an unwinder that reads beyond the end. */
static _Alignas(16) unsigned char stack[STACK_BYTES + 65536];

static ULONG_PTR stack_end_of(HANDLE thread) {
    struct {
        NTSTATUS exit;
        PVOID block;
        PVOID ids[2];
        ULONG_PTR affinity;
        LONG priorities[2];
    } facts = {0};
    if (!ask_thread || ask_thread(thread, 0, &facts, sizeof facts, NULL) != 0 || !facts.block)
        return 0;
    return (ULONG_PTR)((NT_TIB *)facts.block)->StackBase;
}

static void find_threads(void) {
    HANDLE all[MOST_THREADS];
    unsigned found = 0;
    HANDLE last = NULL, next;
    ACCESS_MASK rights = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION;
    while (found < MOST_THREADS &&
           next_thread(GetCurrentProcess(), last, rights, 0, 0, &next) == 0)
        last = all[found++] = next;
    for (unsigned i = 0; i < thread_count; i++)
        threads[i].is_seen = 0;
    for (unsigned i = 0; i < found; i++) {
        DWORD id = GetThreadId(all[i]);
        Thread *known = NULL;
        for (unsigned k = 0; k < thread_count; k++)
            if (threads[k].id == id)
                known = &threads[k];
        if (id == GetCurrentThreadId() || known || thread_count == MOST_THREADS) {
            if (known)
                known->is_seen = 1;
            CloseHandle(all[i]);
            continue;
        }
        Thread fresh = {all[i], id, 0, stack_end_of(all[i]), ++thread_number, 1};
        QueryThreadCycleTime(all[i], &fresh.cycles);
        threads[thread_count++] = fresh;
    }
    for (unsigned i = 0; i < thread_count;) {
        if (threads[i].is_seen) {
            i++;
            continue;
        }
        CloseHandle(threads[i].handle);
        threads[i] = threads[--thread_count];
    }
}

#ifdef _M_ARM64
#define PC(context) ((context).Pc)
#define SP(context) ((context).Sp)
#else
#define PC(context) ((context).Rip)
#define SP(context) ((context).Rsp)
#endif

/* Addresses inside the stack have to lead into the copy. */
static void move_into_copy(ULONG64 *word, ULONG64 from, ULONG64 length) {
    if (*word - from < length)
        *word = *word - from + (ULONG64)(ULONG_PTR)stack;
}

static void look_at(Thread *thread, ULONG64 cycles) {
    CONTEXT context = {0};
    context.ContextFlags = CONTEXT_CONTROL | CONTEXT_INTEGER;
    /* Nothing between these two may wait for the program. */
    if (SuspendThread(thread->handle) == (DWORD)-1)
        return;
    BOOL is_known = GetThreadContext(thread->handle, &context);
    ULONG64 from = SP(context), length = 0;
    if (is_known && from < thread->stack_end && from % 8 == 0) {
        length = thread->stack_end - from;
        if (length > STACK_BYTES)
            length = STACK_BYTES;
        memcpy(stack, (const void *)(ULONG_PTR)from, length);
    }
    ResumeThread(thread->handle);
    if (!is_known)
        return;

    for (ULONG64 at = 0; at + 8 <= length; at += 8)
        move_into_copy((ULONG64 *)(stack + at), from, length);
#ifdef _M_ARM64
    for (int i = 0; i < 31; i++)
        move_into_copy(&context.X[i], from, length);
    move_into_copy(&context.Sp, from, length);
#else
    for (ULONG64 *word = &context.Rax; word <= &context.R15; word++)
        move_into_copy(word, from, length);
#endif

    uint64_t values[FACTS + MOST_FRAMES] = {PC(context)};
    unsigned count = FACTS;
    ULONG64 low = (ULONG64)(ULONG_PTR)stack, high = low + length;
    while (count < FACTS + MOST_FRAMES && SP(context) >= low && SP(context) + 8 <= high) {
        ULONG64 before = SP(context), image;
        PRUNTIME_FUNCTION entry = RtlLookupFunctionEntry(PC(context), &image, NULL);
        if (entry) {
            PVOID data;
            ULONG64 frame;
            RtlVirtualUnwind(UNW_FLAG_NHANDLER, image, PC(context), entry, &context, &data,
                             &frame, NULL);
        } else if (count > FACTS) {
            break;
        } else {
            /* A function that keeps nothing on the stack. */
#ifdef _M_ARM64
            PC(context) = context.Lr;
#else
            PC(context) = *(const ULONG64 *)(ULONG_PTR)SP(context);
            SP(context) += 8;
#endif
        }
        if (PC(context) == 0 || (SP(context) <= before && count > FACTS))
            break;
        values[count++] = PC(context);
    }
    write_sample(thread->number, cycles / 1000 + 1, values, count);
}

static uint64_t time_of(FILETIME a, FILETIME b) {
    uint64_t first = (uint64_t)a.dwHighDateTime << 32 | a.dwLowDateTime;
    uint64_t second = (uint64_t)b.dwHighDateTime << 32 | b.dwLowDateTime;
    return (first + second) * 100;
}

static DWORD WINAPI watch(void *unused) {
    (void)unused;
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    for (unsigned tick = 0; !atomic_load(&words[IS_FULL]); tick++) {
        /* Some threads only live for a moment. */
        if (tick % 4 == 0)
            find_threads();
        if (tick % 32 == 0) {
            FILETIME start, end, inside, own;
            uint64_t all = 0, mine = 0;
            if (GetProcessTimes(GetCurrentProcess(), &start, &end, &inside, &own))
                all = time_of(inside, own);
            if (GetThreadTimes(GetCurrentThread(), &start, &end, &inside, &own))
                mine = time_of(inside, own);
            words[WORKED] = all > mine ? all - mine : 0;
        }
        if (WaitForSingleObject(stop_watching, 1) != WAIT_TIMEOUT)
            break;
        for (unsigned i = 0; i < thread_count; i++) {
            ULONG64 cycles = 0;
            if (!QueryThreadCycleTime(threads[i].handle, &cycles))
                continue;
            ULONG64 worked = cycles - threads[i].cycles;
            threads[i].cycles = cycles;
            /* One that waited isn't interesting. */
            if (worked > 20000)
                look_at(&threads[i], worked);
        }
    }
    return 0;
}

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

__attribute__((destructor)) static void clover_measured(void) {
    if (watcher) {
        SetEvent(stop_watching);
        WaitForSingleObject(watcher, 200);
    }
}

__attribute__((constructor)) static void clover_measure(void) {
    static wchar_t path[4096];
    DWORD length = GetEnvironmentVariableW(L"CLOVER_PROFILE", path, 4096);
    if (length == 0 || length >= 4096)
        return;
    /* Programs that this one starts are not measured. */
    SetEnvironmentVariableW(L"CLOVER_PROFILE", NULL);
    HANDLE file = CreateFileW(path, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_DELETE,
                              NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE)
        return;
    HANDLE mapping = CreateFileMappingW(file, NULL, PAGE_READWRITE, 0, FILE_BYTES, NULL);
    if (mapping)
        words = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, FILE_BYTES);
    HMODULE system = GetModuleHandleW(L"ntdll.dll");
    next_thread = (NextThread)(void *)GetProcAddress(system, "NtGetNextThread");
    ask_thread = (AskThread)(void *)GetProcAddress(system, "NtQueryInformationThread");
    if (!words || !next_thread)
        return;
    add_modules();
    prepare_head();
    /* Otherwise, Windows only looks at its clock 64 times in a second. */
    HMODULE clock = LoadLibraryW(L"winmm.dll");
    if (clock) {
        typedef UINT(WINAPI * Begin)(UINT);
        Begin begin = (Begin)(void *)GetProcAddress(clock, "timeBeginPeriod");
        if (begin)
            begin(1);
    }
    stop_watching = CreateEventW(NULL, TRUE, FALSE, NULL);
    watcher = CreateThread(NULL, 0, watch, NULL, 0, NULL);
}

#endif

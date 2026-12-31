/* Finds the numbers that the app writes while the program runs: a small file that both have
   in their memory. Linked into every program that runs with live numbers. */

#include <stdlib.h>

const volatile union clover_live_slot *clover_live_board;

#ifdef _WIN32
#include <windows.h>

__attribute__((constructor)) static void clover_live_start(void) {
    wchar_t path[1024];
    DWORD length = GetEnvironmentVariableW(L"CLOVER_LIVE", path, 1024);
    if (!length || length >= 1024)
        return;
    HANDLE file = CreateFileW(path, GENERIC_READ,
                              FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL,
                              OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE)
        return;
    HANDLE mapping = CreateFileMappingW(file, NULL, PAGE_READONLY, 0, 0, NULL);
    CloseHandle(file);
    if (!mapping)
        return;
    clover_live_board = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
    CloseHandle(mapping);
}
#else
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

__attribute__((constructor)) static void clover_live_start(void) {
    const char *path = getenv("CLOVER_LIVE");
    int file = path ? open(path, O_RDONLY | O_CLOEXEC) : -1;
    if (file < 0)
        return;
    struct stat about;
    if (!fstat(file, &about) && about.st_size > 0) {
        void *board = mmap(NULL, (size_t)about.st_size, PROT_READ, MAP_SHARED, file, 0);
        if (board != MAP_FAILED)
            clover_live_board = board;
    }
    close(file);
}
#endif

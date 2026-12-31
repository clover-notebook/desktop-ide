#!/usr/bin/env bash
# Tries the compiler and the debugger that the app includes on a Mac:
#   scripts/try-mac-toolchain.sh toolchain
# Without Xcode and its Command Line Tools it shows that people need neither.
set -uo pipefail

processor=$(uname -m)
bin=$(cd "$1/$processor/bin" && pwd)
folder=$(mktemp -d)/été\ 1
mkdir "$folder"
cd "$folder" || exit 1
failed=0
# Ends what stands still, because GitHub loses all words of a job that takes too long.
limit() { perl -e 'alarm shift; exec @ARGV or exit 1' "$@"; } # seconds, command
# Whether something started one of the programs in /usr/bin that only ask to install tools.
asked() {
  sleep 1
  pkill -9 -f "Install Command Line Developer Tools"
}
if asked; then echo "Something else had asked for Apple's tools before"; fi
try() { # words, command
  if "${@:2}" > said.txt 2>&1; then echo "ok: $1"; else echo "NOT ok: $1"; head -40 said.txt; failed=1; fi
  if asked; then echo "NOT ok: macOS offered Apple's tools during this: $1"; failed=1; fi
}
says() { # words, command
  local output
  output=$(limit 120 "${@:2}" 2>&1)
  [[ "$output" == *"$1"* ]] || { echo "$output"; return 1; }
}

cat > hello.c <<'C'
#include <complex.h>
#include <dirent.h>
#include <dispatch/dispatch.h>
#include <errno.h>
#include <fts.h>
#include <iconv.h>
#include <locale.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <math.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/xattr.h>
#include <termios.h>
#include <time.h>
#include <wchar.h>
static int count;
static void *work(void *unused) { count += 41; return unused; }
int main(void) {
    pthread_t thread;
    pthread_create(&thread, NULL, work, NULL);
    pthread_join(thread, NULL);
    struct stat facts;
    if (stat("/", &facts) != 0) return 1;
    DIR *folder = opendir(".");
    while (readdir(folder)) {}
    closedir(folder);
    iconv_t change = iconv_open("UTF-8", "ISO-8859-1");
    iconv_close(change);
    int answer = count + (int)creal(cexp(0));
    printf("answer %d %.3f %d\n", answer, sqrt(2), mach_absolute_time() > 0);
    return 0;
}
C
# These functions have other names in programs that ask for everything of Apple.
cat > apple.c <<'C'
#define _DARWIN_C_SOURCE
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/select.h>
int main(void) {
    char path[PATH_MAX];
    struct timeval none = {0};
    FILE *file = fopen("apple.c", "r");
    FILE *command = popen("true", "r");
    if (!file || !command || !realpath("apple.c", path) || select(0, NULL, NULL, NULL, &none) != 0) return 1;
    fclose(file);
    pclose(command);
    puts("other names");
    return 0;
}
C
cat > hello.cpp <<'C'
#include <expected>
#include <filesystem>
#include <iostream>
#include <map>
#include <print>
#include <regex>
#include <stdexcept>
#include <thread>
int main() {
    std::map<std::string, int> values{{"answer", 40}};
    std::jthread([&] { values["answer"] += 2; }).join();
    try {
        throw std::runtime_error("thrown");
    } catch (const std::exception &error) {
        std::println("{} {}", error.what(), values["answer"]);
    }
    std::cout << std::filesystem::exists(".") << std::regex_match("abc", std::regex("[a-c]+")) << '\n';
}
C
cat > early.cpp <<'C'
#include <iostream>
struct Loud {
    Loud() { std::cout << "before main, "; }
};
static Loud loud;
int main() { std::cout << "then main\n"; }
C
cat > wrong.c <<'C'
#include <stdlib.h>
int main(int count, char **words) {
    (void)words;
    int *numbers = malloc(4 * sizeof *numbers);
    numbers[0] = 1;
    int sum = numbers[count + 3];
    free(numbers);
    return sum == 12345;
}
C

"$bin/clang" -v 2>&1 | head -4
try "C" "$bin/clang" -std=c17 -Wall -g hello.c -o hello -liconv -lm
try "it runs" says "answer 42 1.414 1" ./hello
try "everything of Apple" "$bin/clang" -Wall apple.c -o apple
try "it runs" says "other names" ./apple
try "C++" "$bin/clang++" -std=c++23 -Wall -g hello.cpp -o hello-cpp
try "it runs" says "thrown 42" ./hello-cpp
try "an object outside of functions that prints" "$bin/clang++" early.cpp -o early
try "it runs" says "before main, then main" ./early
try "C++ with optimization" "$bin/clang++" -O2 -std=c++23 hello.cpp -c -o hello.o
try "checks" "$bin/clang" -g -fsanitize=address,undefined wrong.c -o wrong
try "they find a mistake at its line" says "wrong.c:6" ./wrong
try "the check for threads" "$bin/clang" -g -fsanitize=thread hello.c -o threads -liconv
try "it runs" says "answer 42" ./threads
try "coverage" "$bin/clang" -fprofile-instr-generate -fcoverage-mapping hello.c -o covered -liconv
try "it runs" env LLVM_PROFILE_FILE=counts.raw ./covered
try "its counts" "$bin/llvm-profdata" merge counts.raw -o counts
try "its lines" says "SF:" "$bin/llvm-cov" export -format=lcov covered -instr-profile counts
try "a library" "$bin/clang" -dynamiclib -xc - -o libown.dylib <<< 'int own(void) { return 1; }'
cat > opengl.c <<'C'
#include <OpenGL/gl.h>
#include <OpenGL/glu.h>
#include <stdio.h>
void objc_msgSend(void);
int main(void) {
    printf("%s", glBegin && glCreateProgram && gluLookAt && objc_msgSend ? "all there" : "missing");
    return 0;
}
C
# Cocoa stands for other libraries, which the linker has to find.
try "OpenGL and windows" "$bin/clang" opengl.c -o opengl -framework OpenGL -framework Cocoa
try "it runs" says "all there" ./opengl
mkdir part
cat > part/CMakeLists.txt <<'C'
cmake_minimum_required(VERSION 3.20)
project(Part C CXX)
add_library(part STATIC part.c)
add_library(moving SHARED part.c)
add_executable(whole whole.cpp)
target_link_libraries(whole part)
C
echo 'int part(void) { return 42; }' > part/part.c
echo '#include <iostream>
extern "C" int part(void);
int main() { std::cout << "part " << part() << "\n"; }' > part/whole.cpp
# As the app starts CMake: the tools in /usr/bin would only ask to install something.
with_cmake() {
  export CC=$bin/clang CXX=$bin/clang++ PATH="$bin/../stand-ins:$PATH"
  cmake -S part -B part/built && cmake --build part/built
}
if command -v cmake > /dev/null && command -v ninja > /dev/null; then
  export CMAKE_GENERATOR=Ninja
  try "CMake" limit 300 bash -c "$(declare -f with_cmake); bin='$bin'; with_cmake"
  try "it runs" says "part 42" part/built/whole
fi
try "clangd" says "clangd version" "$bin/clangd" --version
otool=$bin/llvm-otool
echo "Who asked for Apple's tools:"
log show --last 10m --style compact 2> /dev/null | grep "installation request from" | cut -c 1-300
echo "The program uses:"; "$otool" -L hello-cpp | tail -n +2

cat > debug.py <<'P'
import atexit, json, os, subprocess, sys, threading, queue
adapter, program, source, line = sys.argv[1:]
words = dict(os.environ, LLDB_DEBUGSERVER_LOG_FILE="debugserver.log", LLDB_DEBUGSERVER_LOG_FLAGS="0xffff")
# Its errors go into a file, or this script would wait for it also after it gave up.
server = subprocess.Popen([adapter], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open("lldb.log", "w"), env=words)
atexit.register(server.kill)
said, number = queue.Queue(), 0
def listen():
    while True:
        size = None
        while (head := server.stdout.readline().strip()):
            size = int(head.split(b":")[1]) if head.lower().startswith(b"content-length") else size
        if size is None: return said.put(None)
        said.put(json.loads(server.stdout.read(size)))
threading.Thread(target=listen, daemon=True).start()
def ask(command, **arguments):
    global number
    number += 1
    body = json.dumps({"seq": number, "type": "request", "command": command, "arguments": arguments}).encode()
    server.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    server.stdin.flush()
def wait(fits):
    while True:
        try:
            message = said.get(timeout=30)
        except queue.Empty:
            sys.exit("LLDB says nothing anymore")
        print(json.dumps(message)[:400])
        if message is None or message.get("success") is False: sys.exit("LLDB failed")
        if fits(message): return message
answer = lambda command: lambda message: message.get("command") == command and message["type"] == "response"
event = lambda name: lambda message: message.get("event") == name
ask("initialize", adapterID="lldb"); wait(answer("initialize"))
ask("launch", program=program); wait(event("initialized"))
ask("setBreakpoints", source={"path": source}, breakpoints=[{"line": int(line)}]); wait(answer("setBreakpoints"))
ask("configurationDone")
stop = wait(event("stopped"))["body"]
ask("stackTrace", threadId=stop["threadId"]); frame = wait(answer("stackTrace"))["body"]["stackFrames"][0]
ask("evaluate", expression="answer", frameId=frame["id"], context="watch")
print("value", wait(answer("evaluate"))["body"]["result"])
ask("disconnect", terminateDebuggee=True); wait(answer("disconnect"))
P
line=$(grep -n 'printf("answer' hello.c | cut -d : -f 1)
if [ -x "$bin/lldb-dap" ]; then
  python=$(command -v python3.14 python3.13 python3.12 python3 | head -1)
  debug() { says "value 42" "$python" debug.py "$bin/lldb-dap" "$PWD/hello" "$PWD/hello.c" "$line"; }
  try "the debugger stops and shows a value" debug
  if [ "$failed" = 1 ]; then tail -20 debugserver.log | cut -c 1-300; cat lldb.log; fi
fi
exit "$failed"

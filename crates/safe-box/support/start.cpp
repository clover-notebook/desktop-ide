// Linked into every C++ program of the safe box. The C++ library ends a program
// without a word when nothing catches an exception. This says which one it was,
// like the libraries of GCC and Clang do. The web IDE has the same.
#include <cstdio>
#include <cstdlib>
#include <cxxabi.h>
#include <exception>
#include <typeinfo>

extern "C" int __real___main_void();
extern "C" int __wrap___main_void() {
  try {
    return __real___main_void();
  } catch (...) {
    std::terminate();
  }
}

static void explain() {
  const std::type_info *type = abi::__cxa_current_exception_type();
  if (!type) {
    std::fputs("terminate called without an active exception\n", stderr);
    std::abort();
  }
  int status = 0;
  const char *name =
      abi::__cxa_demangle(type->name(), nullptr, nullptr, &status);
  std::fflush(nullptr);
  std::fprintf(stderr,
               "terminate called after throwing an instance of '%s'\n",
               name ? name : type->name());
  try {
    throw;
  } catch (const std::exception &exception) {
    std::fprintf(stderr, "  what():  %s\n", exception.what());
  } catch (...) {
  }
  std::abort();
}

// Early, so that it is there for the constructors of the program's variables.
__attribute__((constructor(101))) static void install() {
  std::set_terminate(explain);
}

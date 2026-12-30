#include <pocketpy.h>
#include <stdio.h>

// Python can call this function of C.
static bool dice(int argc, py_StackRef argv) {
    PY_CHECK_ARGC(1);
    PY_CHECK_ARG_TYPE(0, tp_int);
    static unsigned state = 5;
    state = state * 1103515245u + 12345u;
    int sides = (int)py_toint(py_arg(0));
    py_newint(py_retval(), (int)(state / 65536 % 32768) % sides + 1);
    return true;
}

static const char *rules = "class Hero:\n"
                           "    def __init__(self, name, strength):\n"
                           "        self.name = name\n"
                           "        self.strength = strength\n"
                           "\n"
                           "heroes = [Hero('Ada', 5), Hero('Linus', 3)]\n"
                           "for hero in heroes:\n"
                           "    rolls = [dice(6) for _ in range(3)]\n"
                           "    print(f'{hero.name} rolls {rolls} and scores {sum(rolls) + hero.strength}')\n"
                           "best = max(heroes, key=lambda hero: hero.strength).name\n";

int main(void) {
    py_initialize();
    py_bindfunc(py_getmodule("__main__"), "dice", dice);
    bool works = py_exec(rules, "rules.py", EXEC_MODE, NULL);
    if (works)
        printf("C reads from Python: %s is the strongest.\n", py_tostr(py_getglobal(py_name("best"))));
    else
        py_printexc();
    py_finalize();
    return works ? 0 : 1;
}

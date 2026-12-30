#include <stdio.h>
#include <string.h>
#include "wren.h"

static void write(WrenVM *vm, const char *text) { fputs(text, stdout); }

static void report(WrenVM *vm, WrenErrorType type, const char *module, int line, const char *message) {
    fprintf(stderr, "line %d: %s\n", line, message);
}

// What the script calls as Ship.speed(sails).
static void speed(WrenVM *vm) {
    double sails = wrenGetSlotDouble(vm, 1);
    wrenSetSlotDouble(vm, 0, 2 + sails * 1.5);
}

static WrenForeignMethodFn find(WrenVM *vm, const char *module, const char *class_name,
                                bool is_static, const char *signature) {
    return strcmp(class_name, "Ship") == 0 && strcmp(signature, "speed(_)") == 0 ? speed : NULL;
}

int main(void) {
    WrenConfiguration settings;
    wrenInitConfiguration(&settings);
    settings.writeFn = write;
    settings.errorFn = report;
    settings.bindForeignMethodFn = find;

    WrenVM *vm = wrenNewVM(&settings);
    const char *script =
        "class Ship {\n"
        "  foreign static speed(sails)\n"
        "}\n"
        "for (sails in 1..4) {\n"
        "  System.print(\"%(sails) sails: %(Ship.speed(sails)) knots\")\n"
        "}\n"
        "var crew = [\"Ada\", \"Linus\", \"Grace\"]\n"
        "System.print(crew.where {|name| name.count > 3 }.join(\" and \"))\n";
    WrenInterpretResult result = wrenInterpret(vm, "main", script);
    wrenFreeVM(vm);
    return result == WREN_RESULT_SUCCESS ? 0 : 1;
}

#include <quickjs.h>
#include <stdio.h>
#include <string.h>

// A function in C that scripts can call.
static JSValue say(JSContext *js, JSValueConst self, int count, JSValueConst *values) {
    for (int i = 0; i < count; i++) {
        const char *text = JS_ToCString(js, values[i]);
        if (!text) return JS_EXCEPTION;
        printf("%s%s", i ? " " : "", text);
        JS_FreeCString(js, text);
    }
    putchar('\n');
    return JS_UNDEFINED;
}

int main(void) {
    JSRuntime *runtime = JS_NewRuntime();
    JSContext *js = JS_NewContext(runtime);
    JSValue world = JS_GetGlobalObject(js);
    JS_SetPropertyStr(js, world, "say", JS_NewCFunction(js, say, "say", 1));

    const char *script =
        "const plants = [{ name: 'Clover', leaves: 3 }, { name: 'Fern', leaves: 24 }];\n"
        "for (const { name, leaves } of plants) say(`${name} has ${leaves} leaves`);\n"
        "say('2 to the 100th is', 2n ** 100n);\n"
        "plants.reduce((sum, plant) => sum + plant.leaves, 0);";
    JSValue result = JS_Eval(js, script, strlen(script), "script.js", JS_EVAL_TYPE_GLOBAL);

    if (JS_IsException(result)) {
        JSValue mistake = JS_GetException(js);
        const char *text = JS_ToCString(js, mistake);
        printf("The script failed: %s\n", text);
        JS_FreeCString(js, text);
        JS_FreeValue(js, mistake);
    } else {
        int32_t leaves;
        JS_ToInt32(js, &leaves, result);
        printf("Back in C: %d leaves in all\n", leaves);
    }
    JS_FreeValue(js, result);
    JS_FreeValue(js, world);
    JS_FreeContext(js);
    JS_FreeRuntime(runtime);
    return 0;
}

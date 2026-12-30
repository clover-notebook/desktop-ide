#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "isocline.h"

static const char *commands[] = {"sail", "anchor", "repair", "help", "leave", NULL};

// Runs when someone presses Tab.
static void complete(ic_completion_env_t *known, const char *written) {
    ic_add_completions(known, written, commands);
}

int main(void) {
    ic_set_history(NULL, 100);
    ic_set_default_completer(complete, NULL);
    ic_println("[b]Your ship is ready.[/b] Try [green]sail[/], press [green]Tab[/], or write [green]leave[/].");

    // NULL means that nobody will write anything more.
    for (char *line; (line = ic_readline("ship")) != NULL; free(line)) {
        if (strcmp(line, "leave") == 0) {
            free(line);
            break;
        }
        if (line[0] != '\0')
            ic_printf("The crew hears: [cyan]%s[/]\n", line);
    }
    ic_println("Fair winds!");
}

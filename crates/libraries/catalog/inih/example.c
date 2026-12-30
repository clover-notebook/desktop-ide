#include <ini.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    char name[40];
    int volume, lives;
} Settings;

// Runs for each line with a value.
static int on_value(void *user, const char *section, const char *name, const char *value) {
    Settings *settings = user;
    if (!strcmp(section, "player") && !strcmp(name, "name"))
        snprintf(settings->name, sizeof settings->name, "%s", value);
    else if (!strcmp(section, "player") && !strcmp(name, "lives"))
        settings->lives = atoi(value);
    else if (!strcmp(section, "sound") && !strcmp(name, "volume"))
        settings->volume = atoi(value);
    else
        printf("Nobody knows %s in [%s]\n", name, section);
    return 1;
}

int main(void) {
    // ini_parse reads a file in the same way.
    const char *text = "; What the player chose\n"
                       "[player]\n"
                       "name = Clover\n"
                       "lives = 3\n"
                       "[sound]\n"
                       "volume = 80\n"
                       "echo = yes\n";
    Settings settings = {"nobody", 50, 1};
    int wrong_line = ini_parse_string(text, on_value, &settings);
    if (wrong_line) printf("Line %d can't be read\n", wrong_line);
    printf("%s has %d lives and plays at volume %d\n", settings.name, settings.lives, settings.volume);
    return 0;
}

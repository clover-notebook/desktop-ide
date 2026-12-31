#include <expat.h>
#include <stdio.h>
#include <string.h>

// Expat calls these for each tag as it comes along.
static void XMLCALL opened(void *data, const char *name, const char **attributes) {
    int *depth = data;
    printf("%*s%s", *depth * 4, "", name);
    for (int i = 0; attributes[i]; i += 2) printf("  %s = %s", attributes[i], attributes[i + 1]);
    putchar('\n');
    ++*depth;
}

static void XMLCALL closed(void *data, const char *name) {
    (void)name;
    --*(int *)data;
}

static void read_all(const char *text) {
    int depth = 0;
    XML_Parser parser = XML_ParserCreate(NULL);
    XML_SetUserData(parser, &depth);
    XML_SetElementHandler(parser, opened, closed);

    // A file or a download arrives in pieces, so this gives Expat 20 bytes at a time.
    size_t left = strlen(text);
    while (left > 0) {
        int part = left < 20 ? (int)left : 20;
        left -= (size_t)part;
        if (XML_Parse(parser, text, part, left == 0) == XML_STATUS_ERROR) {
            printf("Line %lu: %s\n", (unsigned long)XML_GetCurrentLineNumber64(parser),
                   XML_ErrorString(XML_GetErrorCode(parser)));
            break;
        }
        text += part;
    }
    XML_ParserFree(parser);
}

int main(void) {
    read_all("<garden>\n"
             "  <bed place='sunny'><plant name='tomato' count='4'/><plant name='basil' count='9'/></bed>\n"
             "  <bed place='shady'><plant name='fern' count='2'/></bed>\n"
             "</garden>\n");
    puts("\nAnd with a mistake:");
    read_all("<garden>\n  <bed>\n</garden>\n");
    return 0;
}

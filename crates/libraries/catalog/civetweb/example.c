#include <civetweb.h>
#include <stdio.h>

static int visitors;

// Answers everyone who opens the page.
static int welcome(struct mg_connection *visitor, void *data) {
    (void)data;
    const struct mg_request_info *asked = mg_get_request_info(visitor);
    char page[200];
    int length = snprintf(page, sizeof page, "<h1>Welcome aboard</h1>You asked for %s and are visitor %d.",
                          asked->local_uri, ++visitors);
    mg_send_http_ok(visitor, "text/html", length);
    mg_write(visitor, page, (size_t)length);
    return 200;
}

int main(void) {
    const char *options[] = {"listening_ports", "127.0.0.1:0", "num_threads", "4", NULL};
    mg_init_library(0);
    struct mg_context *server = mg_start(NULL, NULL, options);
    if (!server) {
        puts("The server can't start.");
        return 1;
    }
    mg_set_request_handler(server, "/", welcome, NULL);
    struct mg_server_port port;
    mg_get_server_ports(server, 1, &port);
    puts("The server is ready.");

    // Usually a browser asks. Here the program visits itself, so that it ends.
    char problem[100];
    struct mg_connection *visit =
        mg_download("127.0.0.1", port.port, 0, problem, sizeof problem, "GET /deck HTTP/1.0\r\n\r\n");
    if (visit) {
        char page[200];
        int length = mg_read(visit, page, sizeof page - 1);
        page[length > 0 ? length : 0] = '\0';
        printf("It answers: %s\n", page);
        mg_close_connection(visit);
    } else {
        puts(problem);
    }

    // Remove these lines and write getchar() to keep it open for your browser.
    mg_stop(server);
    mg_exit_library();
    return visit ? 0 : 1;
}

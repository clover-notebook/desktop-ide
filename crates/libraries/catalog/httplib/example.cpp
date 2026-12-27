#include <iostream>
#include <thread>

#include "httplib.h"

int main() {
    httplib::Server server;
    server.Get("/hello/(.+)", [](const httplib::Request& request, httplib::Response& answer) {
        answer.set_content("Hello " + request.matches[1].str() + "!", "text/plain");
    });

    // The server answers on this computer only, at a port that is free.
    int port = server.bind_to_any_port("127.0.0.1");
    std::thread thread([&] { server.listen_after_bind(); });
    server.wait_until_ready();

    httplib::Client client("127.0.0.1", port);
    if (auto answer = client.Get("/hello/Ada")) std::cout << answer->status << ": " << answer->body << '\n';

    server.stop();
    thread.join();
}

#include <chrono>
#include <crow.h>
#include <iostream>
#include <string>

int main() {
    crow::SimpleApp app;
    app.loglevel(crow::LogLevel::Warning);

    CROW_ROUTE(app, "/")([] {
        return "<h1>Hello from C++</h1><p>Try <a href='/add/20/22'>/add/20/22</a></p>";
    });
    CROW_ROUTE(app, "/add/<int>/<int>")([](int a, int b) {
        crow::json::wvalue answer;
        answer["sum"] = a + b;
        return answer;
    });

    // Asks itself first, without a browser.
    app.validate();
    for (std::string address : {"/add/20/22", "/nowhere"}) {
        crow::request question;
        crow::response answer;
        question.url = address;
        app.handle_full(question, answer);
        std::cout << address << " answers " << answer.code << ' ' << answer.body << '\n';
    }

    // Remove the line with "stop" to keep it running, and open the address in a browser.
    std::cout << "Now at http://localhost:18080 for a moment\n" << std::flush;
    auto server = app.bindaddr("127.0.0.1").port(18080).run_async();
    app.wait_for_server_start();
    std::this_thread::sleep_for(std::chrono::seconds(1));
    app.stop();
    server.wait();
}

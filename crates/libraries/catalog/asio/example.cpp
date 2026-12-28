#include <asio.hpp>
#include <chrono>
#include <iostream>

using asio::ip::tcp;

int main() {
    asio::io_context context;

    // Two timers wait at the same time, on one thread.
    asio::steady_timer slow(context, std::chrono::milliseconds(300));
    asio::steady_timer fast(context, std::chrono::milliseconds(100));
    slow.async_wait([](asio::error_code) { std::cout << "300 milliseconds\n"; });
    fast.async_wait([](asio::error_code) { std::cout << "100 milliseconds\n"; });

    // A server and a client in the same program, on this computer only
    tcp::acceptor server(context, tcp::endpoint(asio::ip::address_v4::loopback(), 0));
    server.async_accept([](asio::error_code error, tcp::socket guest) {
        if (!error) asio::write(guest, asio::buffer("Hello from the server\n", 22));
    });
    tcp::socket client(context);
    client.connect(server.local_endpoint());
    context.run();

    char text[22];
    asio::read(client, asio::buffer(text));
    std::cout.write(text, sizeof text);
}

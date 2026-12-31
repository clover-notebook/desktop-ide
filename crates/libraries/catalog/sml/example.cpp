#include <boost/sml.hpp>
#include <iostream>

namespace sml = boost::sml;

struct Coin {
    int cents;
};
struct Push {};

// A gate that opens for a coin of 50 cents or more, for one person
struct Gate {
    auto operator()() const {
        using namespace sml;
        auto is_enough = [](const Coin &coin) { return coin.cents >= 50; };
        auto open = [] { std::cout << "  click, it opens\n"; };
        auto refuse = [] { std::cout << "  too little, here is your coin\n"; };
        auto close = [] { std::cout << "  someone goes through\n"; };
        return make_transition_table(
            *"locked"_s + event<Coin>[is_enough] / open = "open"_s,
             "locked"_s + event<Coin>[!is_enough] / refuse,
             "open"_s   + event<Push> / close            = "locked"_s);
    }
};

int main() {
    using namespace sml;
    sm<Gate> gate;
    auto show = [&](const char *what) {
        std::cout << what << ": " << (gate.is("open"_s) ? "open" : "locked") << '\n';
    };
    show("At first");
    gate.process_event(Push{});
    show("After a push");
    gate.process_event(Coin{20});
    show("After 20 cents");
    gate.process_event(Coin{50});
    show("After 50 cents");
    gate.process_event(Push{});
    show("After a push");
}

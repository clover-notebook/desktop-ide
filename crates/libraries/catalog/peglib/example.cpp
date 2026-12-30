#include <peglib.h>

#include <any>
#include <iostream>
#include <string>

int main() {
    // A calculator: * and / come before + and -.
    peg::parser calculator(R"(
        Sum      <- Product (('+' / '-') Product)*
        Product  <- Value (('*' / '/') Value)*
        Value    <- Number / '(' Sum ')'
        Number   <- < [0-9]+ ('.' [0-9]+)? >
        %whitespace <- [ \t]*
    )");
    calculator.set_logger([](std::size_t, std::size_t column, const std::string &why) {
        std::cout << "  at letter " << column << ": " << why << '\n';
    });

    calculator["Number"] = [](const peg::SemanticValues &parts) { return parts.token_to_number<double>(); };
    calculator["Product"] = [](const peg::SemanticValues &parts) {
        double result = std::any_cast<double>(parts[0]);
        for (std::size_t i = 1; i < parts.size(); i++) result *= std::any_cast<double>(parts[i]);
        return result;
    };
    calculator["Sum"] = [](const peg::SemanticValues &parts) {
        double result = std::any_cast<double>(parts[0]);
        for (std::size_t i = 1; i < parts.size(); i++) result += std::any_cast<double>(parts[i]);
        return result;
    };

    for (const std::string text : {"2 + 3 * 4", "(2 + 3) * 4", "2 + * 4"}) {
        std::cout << text << '\n';
        double result = 0;
        if (calculator.parse(text, result)) std::cout << "  = " << result << '\n';
    }
}

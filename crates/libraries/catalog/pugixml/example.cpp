#include <iostream>
#include <pugixml.hpp>

int main() {
    pugi::xml_document library;
    library.load_string(R"(
        <library>
            <book year="1965"><title>Dune</title></book>
            <book year="1815"><title>Emma</title></book>
        </library>)");

    for (pugi::xml_node book : library.child("library").children("book"))
        std::cout << book.child_value("title") << " (" << book.attribute("year").as_int() << ")\n";

    pugi::xml_node old = library.select_node("//book[@year < 1900]").node();
    std::cout << "Before 1900: " << old.child_value("title") << '\n';
    library.child("library").remove_child(old);
    library.save(std::cout, "  ");
}

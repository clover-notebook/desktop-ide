#include <catch2/catch_session.hpp>
#include <catch2/catch_test_macros.hpp>

#include <vector>

TEST_CASE("A list grows and shrinks") {
    std::vector<int> list = {1, 2, 3};

    SECTION("adding makes it longer") {
        list.push_back(4);
        REQUIRE(list.size() == 4);
        CHECK(list.back() == 4);
    }
    SECTION("clearing makes it empty") {
        list.clear();
        CHECK(list.empty());
    }
}

int main(int argc, char** argv) {
    return Catch::Session().run(argc, argv);
}

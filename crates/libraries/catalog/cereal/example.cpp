#include <cereal/archives/binary.hpp>
#include <cereal/archives/json.hpp>
#include <cereal/types/string.hpp>
#include <cereal/types/vector.hpp>
#include <iostream>
#include <sstream>

struct Item {
    std::string name;
    int count;

    template <class Archive>
    void serialize(Archive& archive) {
        archive(CEREAL_NVP(name), CEREAL_NVP(count));
    }
};

struct Player {
    std::string name;
    double health = 100;
    std::vector<Item> bag;

    template <class Archive>
    void serialize(Archive& archive) {
        archive(CEREAL_NVP(name), CEREAL_NVP(health), CEREAL_NVP(bag));
    }
};

int main() {
    Player player{"Ada", 87.5, {{"Rope", 1}, {"Apple", 4}}};

    // To a few bytes and back again.
    std::stringstream bytes;
    cereal::BinaryOutputArchive{bytes}(player);
    Player loaded;
    cereal::BinaryInputArchive{bytes}(loaded);
    std::cout << loaded.name << " has " << loaded.bag.size() << " kinds of things, in "
              << bytes.str().size() << " bytes.\n";

    // The same function also makes text that people can read.
    {
        cereal::JSONOutputArchive json(std::cout);
        json(cereal::make_nvp("player", loaded));
    }
    std::cout << '\n';
}

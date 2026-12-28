#include <algorithm>
#include <gtest/gtest.h>
#include <string>

static std::string reversed(std::string text) {
    std::reverse(text.begin(), text.end());
    return text;
}

TEST(Reversed, TurnsAWordAround) {
    EXPECT_EQ(reversed("clover"), "revolc");
}

TEST(Reversed, KeepsAnEmptyText) {
    EXPECT_TRUE(reversed("").empty());
}

TEST(Reversed, TwiceChangesNothing) {
    EXPECT_EQ(reversed(reversed("notebook")), "notebook");
}

int main(int argc, char** argv) {
    testing::InitGoogleTest(&argc, argv);
    return RUN_ALL_TESTS();
}

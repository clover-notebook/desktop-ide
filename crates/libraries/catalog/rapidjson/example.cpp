#include <cstdio>
#include "rapidjson/document.h"
#include "rapidjson/prettywriter.h"
#include "rapidjson/stringbuffer.h"

int main() {
    const char *text = R"({"ship": "Aurora", "crew": ["Ada", "Linus"], "speed": 12.5})";

    rapidjson::Document document;
    if (document.Parse(text).HasParseError()) {
        std::printf("Mistake at letter %zu\n", document.GetErrorOffset());
        return 1;
    }
    std::printf("%s is %.1f knots fast\n", document["ship"].GetString(), document["speed"].GetDouble());

    // New values take their memory from the document.
    auto &memory = document.GetAllocator();
    document["crew"].PushBack("Grace", memory);
    document.AddMember("home", "Brest", memory);

    rapidjson::StringBuffer output;
    rapidjson::PrettyWriter<rapidjson::StringBuffer> writer(output);
    document.Accept(writer);
    std::puts(output.GetString());
}

#include <tinyxml2.h>

#include <cstdio>

int main() {
    const char* text = R"(<garden>
    <plant name="Clover" leaves="3"/>
    <plant name="Fern" leaves="24"/>
</garden>)";

    tinyxml2::XMLDocument document;
    if (document.Parse(text) != tinyxml2::XML_SUCCESS) {
        std::puts(document.ErrorStr());
        return 1;
    }
    auto* garden = document.FirstChildElement("garden");
    for (auto* plant = garden->FirstChildElement("plant"); plant; plant = plant->NextSiblingElement("plant")) {
        std::printf("%s has %d leaves\n", plant->Attribute("name"), plant->IntAttribute("leaves"));
    }

    // One leaf more brings luck.
    garden->FirstChildElement("plant")->SetAttribute("leaves", 4);
    auto* ivy = garden->InsertNewChildElement("plant");
    ivy->SetAttribute("name", "Ivy");
    ivy->SetText("climbs up the wall");

    tinyxml2::XMLPrinter printer;
    document.Print(&printer);
    std::printf("\n%s", printer.CStr());
}

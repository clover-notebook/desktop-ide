#include <inja/inja.hpp>
#include <iostream>

int main() {
    const nlohmann::json order = {
        {"name", "Ada"},
        {"items", {{{"what", "Map"}, {"price", 12}}, {{"what", "Compass"}, {"price", 30}}}},
        {"is_gift", true},
    };

    // A line with nothing but a command leaves no empty line behind.
    inja::Environment templates;
    templates.set_trim_blocks(true);
    std::cout << templates.render(R"(Hello {{ name }},
your {{ length(items) }} things are on the way:
{% for item in items %}
  {{ loop.index1 }}. {{ item.what }} for {{ item.price }}
{% endfor %}
{% if is_gift %}
We wrapped them as a gift.
{% endif %}
)",
                                  order);
}

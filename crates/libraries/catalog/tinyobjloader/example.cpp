#include <tiny_obj_loader.h>

#include <iostream>

// A pyramid. Files from Blender look the same, only longer.
const char* pyramid = R"(
o Pyramid
v -1 0 -1
v 1 0 -1
v 1 0 1
v -1 0 1
v 0 1.5 0
f 4 3 2 1
f 1 2 5
f 2 3 5
f 3 4 5
f 4 1 5
)";

int main() {
    // For a file, use ParseFromFile("model.obj").
    tinyobj::ObjReader reader;
    if (!reader.ParseFromString(pyramid, "")) {
        std::cout << reader.Error();
        return 1;
    }
    const auto& corners = reader.GetAttrib().vertices;
    for (const auto& shape : reader.GetShapes()) {
        const auto& indices = shape.mesh.indices;
        std::cout << shape.name << " has " << corners.size() / 3 << " corners and "
                  << indices.size() / 3 << " triangles:\n";
        for (size_t i = 0; i < indices.size(); i++) {
            const float* corner = &corners[3 * indices[i].vertex_index];
            std::cout << " (" << corner[0] << ", " << corner[1] << ", " << corner[2] << ")"
                      << (i % 3 == 2 ? "\n" : "");
        }
    }
}

#include <Jolt/Jolt.h>

#include <Jolt/Core/Factory.h>
#include <Jolt/Core/JobSystemThreadPool.h>
#include <Jolt/Core/TempAllocator.h>
#include <Jolt/Physics/Body/BodyCreationSettings.h>
#include <Jolt/Physics/Collision/BroadPhase/BroadPhaseLayerInterfaceTable.h>
#include <Jolt/Physics/Collision/BroadPhase/ObjectVsBroadPhaseLayerFilterTable.h>
#include <Jolt/Physics/Collision/ObjectLayerPairFilterTable.h>
#include <Jolt/Physics/Collision/Shape/BoxShape.h>
#include <Jolt/Physics/Collision/Shape/SphereShape.h>
#include <Jolt/Physics/PhysicsSystem.h>
#include <Jolt/RegisterTypes.h>

#include <vector>

#include "raylib.h"
#include "rlgl.h"

constexpr JPH::ObjectLayer GROUND = 0, MOVING = 1;

// Jolt lets boxes and balls rain, and raylib draws them. Space starts it again.
int main() {
    SetConfigFlags(FLAG_MSAA_4X_HINT | FLAG_VSYNC_HINT);
    InitWindow(960, 600, "Rain of boxes and balls");
    SetTargetFPS(60);
    JPH::RegisterDefaultAllocator();
    JPH::Factory::sInstance = new JPH::Factory;
    JPH::RegisterTypes();
    {
        JPH::BroadPhaseLayerInterfaceTable layers(2, 2);
        layers.MapObjectToBroadPhaseLayer(GROUND, JPH::BroadPhaseLayer(0));
        layers.MapObjectToBroadPhaseLayer(MOVING, JPH::BroadPhaseLayer(1));
        JPH::ObjectLayerPairFilterTable pairs(2);
        pairs.EnableCollision(GROUND, MOVING);
        pairs.EnableCollision(MOVING, MOVING);
        JPH::ObjectVsBroadPhaseLayerFilterTable quick(layers, 2, pairs, 2);
        JPH::PhysicsSystem world;
        world.Init(1024, 0, 4096, 4096, layers, quick, pairs);
        JPH::BodyInterface &bodies = world.GetBodyInterface();

        const JPH::Vec3 half(9, 0.5f, 9);
        JPH::BodyCreationSettings floor(new JPH::BoxShape(half), JPH::RVec3(0, -0.5f, 0),
                                        JPH::Quat::sIdentity(), JPH::EMotionType::Static, GROUND);
        bodies.CreateAndAddBody(floor, JPH::EActivation::DontActivate);
        // Four low walls keep them together.
        for (int side = 0; side < 4; side++) {
            const float way = side % 2 ? 8.75f : -8.75f;
            const bool turned = side < 2;
            const JPH::Vec3 size(turned ? 0.25f : 9, 1, turned ? 9 : 0.25f);
            JPH::BodyCreationSettings wall(new JPH::BoxShape(size), JPH::RVec3(turned ? way : 0, 1, turned ? 0 : way),
                                           JPH::Quat::sIdentity(), JPH::EMotionType::Static, GROUND);
            bodies.CreateAndAddBody(wall, JPH::EActivation::DontActivate);
        }
        std::vector<JPH::BodyID> falling;
        for (int i = 0; i < 260; i++) {
            const JPH::Shape *shape = i % 2 ? static_cast<JPH::Shape *>(new JPH::SphereShape(0.6f))
                                            : new JPH::BoxShape(JPH::Vec3::sReplicate(0.55f));
            const JPH::RVec3 place(i % 5 * 1.4f - 2.8f, 6 + i * 0.35f, i * 7 % 5 * 1.4f - 2.8f);
            JPH::BodyCreationSettings body(shape, place, JPH::Quat::sIdentity(),
                                           JPH::EMotionType::Dynamic, MOVING);
            body.mRestitution = 0.3f;
            falling.push_back(bodies.CreateAndAddBody(body, JPH::EActivation::Activate));
        }

        JPH::TempAllocatorImpl memory(16 * 1024 * 1024);
        JPH::JobSystemThreadPool threads(JPH::cMaxPhysicsJobs, JPH::cMaxPhysicsBarriers);
        const Camera3D camera = {{17, 13, 17}, {0, 2, 0}, {0, 1, 0}, 45, CAMERA_PERSPECTIVE};
        while (!WindowShouldClose()) {
            world.Update(1 / 60.f, 1, &memory, &threads);
            const bool again = IsKeyPressed(KEY_SPACE);

            BeginDrawing();
            ClearBackground({20, 24, 32, 255});
            BeginMode3D(camera);
            DrawCube({0, -0.5f, 0}, 18, 1, 18, {44, 54, 68, 255});
            for (const float way : {-8.75f, 8.75f}) {
                DrawCube({way, 1, 0}, 0.5f, 2, 18, {60, 72, 90, 255});
                DrawCube({0, 1, way}, 18, 2, 0.5f, {52, 63, 79, 255});
            }
            for (int i = 0; i < static_cast<int>(falling.size()); i++) {
                if (again) {
                    const JPH::RVec3 place(i % 5 * 1.4f - 2.8f, 6 + i * 0.35f, i * 7 % 5 * 1.4f - 2.8f);
                    bodies.SetPosition(falling[i], place, JPH::EActivation::Activate);
                    bodies.SetLinearVelocity(falling[i], JPH::Vec3::sZero());
                }
                const JPH::Mat44 matrix = bodies.GetWorldTransform(falling[i]).ToMat44();
                float numbers[16];
                matrix.StoreFloat4x4(reinterpret_cast<JPH::Float4 *>(numbers));
                rlPushMatrix();
                rlMultMatrixf(numbers);
                const Color color = ColorFromHSV(150.f + i * 0.5f, 0.6f, 0.95f);
                if (i % 2) {
                    DrawSphereEx({0, 0, 0}, 0.6f, 10, 14, color);
                    DrawSphereWires({0, 0, 0}, 0.605f, 6, 10, {20, 24, 32, 70});
                } else {
                    DrawCube({0, 0, 0}, 1.1f, 1.1f, 1.1f, color);
                    DrawCubeWires({0, 0, 0}, 1.1f, 1.1f, 1.1f, {20, 24, 32, 200});
                }
                rlPopMatrix();
            }
            EndMode3D();
            DrawText(TextFormat("%i bodies", static_cast<int>(falling.size())), 28, 26, 24, RAYWHITE);
            EndDrawing();
        }
    }
    JPH::UnregisterTypes();
    delete JPH::Factory::sInstance;
    JPH::Factory::sInstance = nullptr;
    CloseWindow();
}

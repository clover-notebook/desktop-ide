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

#include <algorithm>
#include <iostream>
#include <string>

using namespace JPH;

constexpr ObjectLayer GROUND = 0, MOVING = 1;

int main() {
    RegisterDefaultAllocator();
    Factory::sInstance = new Factory;
    RegisterTypes();
    {
        // Moving bodies touch everything, and the ground only touches moving ones.
        BroadPhaseLayerInterfaceTable layers(2, 2);
        layers.MapObjectToBroadPhaseLayer(GROUND, BroadPhaseLayer(0));
        layers.MapObjectToBroadPhaseLayer(MOVING, BroadPhaseLayer(1));
        ObjectLayerPairFilterTable pairs(2);
        pairs.EnableCollision(GROUND, MOVING);
        pairs.EnableCollision(MOVING, MOVING);
        ObjectVsBroadPhaseLayerFilterTable quick(layers, 2, pairs, 2);

        PhysicsSystem world;
        world.Init(1024, 0, 1024, 1024, layers, quick, pairs);
        BodyInterface &bodies = world.GetBodyInterface();
        BodyCreationSettings ground(new BoxShape(Vec3(50, 1, 50)), RVec3(0, -1, 0), Quat::sIdentity(),
                                    EMotionType::Static, GROUND);
        bodies.CreateAndAddBody(ground, EActivation::DontActivate);
        BodyCreationSettings ball(new SphereShape(0.5f), RVec3(0, 10, 0), Quat::sIdentity(),
                                  EMotionType::Dynamic, MOVING);
        ball.mRestitution = 0.7f;
        BodyID falling = bodies.CreateAndAddBody(ball, EActivation::Activate);

        TempAllocatorImpl memory(10 * 1024 * 1024);
        JobSystemThreadPool threads(cMaxPhysicsJobs, cMaxPhysicsBarriers);
        // 60 steps for each second
        for (int step = 0; step < 240; step++) {
            world.Update(1.0f / 60, 1, &memory, &threads);
            float height = static_cast<float>(bodies.GetPosition(falling).GetY());
            if (step % 6 == 0) std::cout << std::string(std::max(0, int(height * 6)), ' ') << "o\n";
        }
    }
    UnregisterTypes();
    delete Factory::sInstance;
    Factory::sInstance = nullptr;
}

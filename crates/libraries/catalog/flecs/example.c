#include <flecs.h>
#include <stdio.h>

typedef struct {
    double x, y;
} Position, Velocity;

// Runs for all things that have both parts.
static void move(ecs_iter_t *it) {
    Position *position = ecs_field(it, Position, 0);
    const Velocity *velocity = ecs_field(it, Velocity, 1);
    for (int i = 0; i < it->count; i++) {
        position[i].x += velocity[i].x;
        position[i].y += velocity[i].y;
        printf("%s is at %.0f, %.0f\n", ecs_get_name(it->world, it->entities[i]), position[i].x, position[i].y);
    }
}

int main(void) {
    ecs_world_t *world = ecs_init();
    ECS_COMPONENT(world, Position);
    ECS_COMPONENT(world, Velocity);
    ECS_SYSTEM(world, move, EcsOnUpdate, Position, [in] Velocity);

    ecs_entity_t bird = ecs_entity(world, {.name = "bird"});
    ecs_set(world, bird, Position, {0, 10});
    ecs_set(world, bird, Velocity, {3, 1});

    ecs_entity_t snail = ecs_entity(world, {.name = "snail"});
    ecs_set(world, snail, Position, {5, 0});
    ecs_set(world, snail, Velocity, {1, 0});

    // It has no speed, so it stays where it is.
    ecs_entity_t tree = ecs_entity(world, {.name = "tree"});
    ecs_set(world, tree, Position, {8, 0});

    for (int round = 1; round <= 3; round++) {
        printf("Round %d\n", round);
        ecs_progress(world, 0);
    }
    return ecs_fini(world);
}

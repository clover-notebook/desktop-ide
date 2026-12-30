#include <flecs.h>
#include <math.h>
#include <raylib.h>

// Three thousand sparks fly around two suns. Each is an entity with three parts.

typedef struct {
    float x, y;
} Position, Velocity;

typedef struct {
    Color color;
} Look;

static const Position suns[] = {{330, 330}, {650, 260}};

static void pull(ecs_iter_t *it) {
    const Position *at = ecs_field(it, Position, 0);
    Velocity *velocity = ecs_field(it, Velocity, 1);
    for (int i = 0; i < it->count; i++) {
        for (int sun = 0; sun < 2; sun++) {
            float x = suns[sun].x - at[i].x, y = suns[sun].y - at[i].y;
            float distance = sqrtf(x * x + y * y + 900);
            float force = 900000 / (distance * distance * distance) * it->delta_time;
            velocity[i].x += x * force;
            velocity[i].y += y * force;
        }
    }
}

static void move(ecs_iter_t *it) {
    Position *at = ecs_field(it, Position, 0);
    const Velocity *velocity = ecs_field(it, Velocity, 1);
    for (int i = 0; i < it->count; i++) {
        at[i].x += velocity[i].x * it->delta_time;
        at[i].y += velocity[i].y * it->delta_time;
    }
}

static void draw(ecs_iter_t *it) {
    const Position *at = ecs_field(it, Position, 0);
    const Velocity *velocity = ecs_field(it, Velocity, 1);
    const Look *look = ecs_field(it, Look, 2);
    for (int i = 0; i < it->count; i++) {
        Vector2 now = {at[i].x, at[i].y};
        Vector2 before = {now.x - velocity[i].x * 0.05f, now.y - velocity[i].y * 0.05f};
        DrawLineEx(before, now, 2, look[i].color);
    }
}

int main(void) {
    SetConfigFlags(FLAG_MSAA_4X_HINT);
    InitWindow(960, 600, "Sparks");
    SetTargetFPS(60);

    ecs_world_t *world = ecs_init();
    ECS_COMPONENT(world, Position);
    ECS_COMPONENT(world, Velocity);
    ECS_COMPONENT(world, Look);
    ECS_SYSTEM(world, pull, EcsOnUpdate, [in] Position, Velocity);
    ECS_SYSTEM(world, move, EcsOnUpdate, Position, [in] Velocity);
    ECS_SYSTEM(world, draw, EcsOnStore, [in] Position, [in] Velocity, [in] Look);

    for (int i = 0; i < 3000; i++) {
        const Position *sun = &suns[i % 2];
        float angle = (float)i * 2.4f, distance = (float)GetRandomValue(60, 200), speed = 950 / sqrtf(distance);
        ecs_entity_t spark = ecs_new(world);
        ecs_set(world, spark, Position, {sun->x + cosf(angle) * distance, sun->y + sinf(angle) * distance});
        ecs_set(world, spark, Velocity, {-sinf(angle) * speed, cosf(angle) * speed});
        ecs_set(world, spark, Look, {ColorFromHSV(i % 2 ? 160 - distance / 5 : 45 - distance / 8, 0.75f, 1)});
    }

    while (!WindowShouldClose()) {
        BeginDrawing();
        ClearBackground((Color){14, 17, 24, 255});
        ecs_progress(world, GetFrameTime());
        for (int sun = 0; sun < 2; sun++) DrawCircle((int)suns[sun].x, (int)suns[sun].y, 12, RAYWHITE);
        EndDrawing();
    }
    ecs_fini(world);
    CloseWindow();
    return 0;
}

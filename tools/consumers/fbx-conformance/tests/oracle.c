#include <float.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include "ufbx.h"

typedef struct {
    size_t draws;
    size_t faces;
    double minimum[3];
    double maximum[3];
} world_bounds;

static world_bounds measure(const ufbx_scene *scene)
{
    world_bounds bounds = { 0, 0, { DBL_MAX, DBL_MAX, DBL_MAX }, { -DBL_MAX, -DBL_MAX, -DBL_MAX } };
    for (size_t i = 0; i < scene->nodes.count; i++) {
        const ufbx_node *node = scene->nodes.data[i];
        const ufbx_mesh *mesh = node->mesh;
        if (!mesh) continue;
        bounds.draws++;
        bounds.faces += mesh->num_faces;
        for (size_t j = 0; j < mesh->num_indices; j++) {
            ufbx_vec3 position = ufbx_get_vertex_vec3(&mesh->skinned_position, j);
            if (mesh->skinned_is_local) {
                position = ufbx_transform_position(&node->geometry_to_world, position);
            }
            for (size_t axis = 0; axis < 3; axis++) {
                if (position.v[axis] < bounds.minimum[axis]) bounds.minimum[axis] = position.v[axis];
                if (position.v[axis] > bounds.maximum[axis]) bounds.maximum[axis] = position.v[axis];
            }
        }
    }
    return bounds;
}

static void print_bounds(world_bounds bounds)
{
    printf("[%.17g, %.17g, %.17g, %.17g, %.17g, %.17g]",
        bounds.minimum[0], bounds.minimum[1], bounds.minimum[2],
        bounds.maximum[0], bounds.maximum[1], bounds.maximum[2]);
}

static void print_error(const ufbx_error *error)
{
    char message[1024];
    ufbx_format_error(message, sizeof(message), error);
    fputs(message, stderr);
}

int main(int argc, char **argv)
{
    if (argc < 2) {
        fputs("Usage: ufbx-oracle FILE [CLIP_FRACTION ...]\n", stderr);
        return 2;
    }
    ufbx_load_opts load = { 0 };
    load.evaluate_skinning = true;
    ufbx_error error;
    ufbx_scene *authored = ufbx_load_file(argv[1], &load, &error);
    if (!authored) {
        print_error(&error);
        return 1;
    }

    world_bounds rest = measure(authored);
    printf("{\n  \"draws\": %zu,\n  \"faces\": %zu,\n  \"unit_meters\": %.17g,\n  \"rest\": ",
        rest.draws, rest.faces, authored->settings.unit_meters);
    print_bounds(rest);
    if (argc == 2) {
        puts(",\n  \"frames\": []\n}");
        ufbx_free_scene(authored);
        return 0;
    }
    if (authored->anim_stacks.count == 0) {
        fputs("No animation stack for requested samples\n", stderr);
        ufbx_free_scene(authored);
        return 1;
    }

    const ufbx_anim_stack *stack = authored->anim_stacks.data[0];
    const double duration = stack->time_end - stack->time_begin;
    printf(",\n  \"duration_seconds\": %.17g,\n  \"frames\": [\n", duration);
    for (int arg = 2; arg < argc; arg++) {
        char *end;
        const double fraction = strtod(argv[arg], &end);
        if (end == argv[arg] || *end || !isfinite(fraction) || fraction < 0.0 || fraction > 1.0) {
            fputs("Expected a clip fraction in [0, 1]\n", stderr);
            ufbx_free_scene(authored);
            return 2;
        }
        const double time = stack->time_begin + fraction * duration;
        ufbx_evaluate_opts opts = { 0 };
        opts.evaluate_skinning = true;
        ufbx_scene *scene = ufbx_evaluate_scene(authored, stack->anim, time, &opts, &error);
        if (!scene) {
            print_error(&error);
            ufbx_free_scene(authored);
            return 1;
        }
        printf("    {\"fraction\": %.17g, \"bounds\": ", fraction);
        print_bounds(measure(scene));
        printf("}%s\n", arg + 1 == argc ? "" : ",");
        ufbx_free_scene(scene);
    }
    puts("  ]\n}");
    ufbx_free_scene(authored);
    return 0;
}
